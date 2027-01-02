//! 開いている作品フォルダ（アプリ、T1-6、D045）：保存していない本文と、ディスクの内容を持つ。
//!
//! アプリはこれを通して本文を保存し、ファイルの監視で知った外部の変更を取り込む。外部の変更は、
//! 保存していない変更が無ければ読み込み直し、あれば「読み込み直す」か「自分の変更を残す」かを選ばせる
//! （マージはフェーズ2）。自分で書いたファイルの通知は、内容がディスクの内容と同じなので無視する。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::assets::{CATALOG_FILE, CatalogEditError, add_entry, assets_relative, set_file};
use crate::bible::{
    FORESHADOW_PAYOFF, FORESHADOW_TYPE, FieldType, body_of, check_value, front_fields, has_front,
    has_unterminated_front, remove_field, set_body, set_field, yaml_scalar,
};
use crate::concept::CONCEPT_FILE;
use crate::flowedit::{
    FlowEdge, StubMeta, StubPlace, chapter_newline, insert_edge, meta_value, moved_block,
    placed_block, remove_meta_line, set_heading_title, stub_text, without_block,
};
use crate::ideas::{
    ADOPTED, FORESHADOW_TYPE_TEXT, IDEAS_DIR, Promotion, UNSORTED, is_idea_path, new_idea_file,
    new_idea_text, summary_line,
};
use crate::layout::{
    LAYOUT_FILE, LayoutError, Point, remove_layout_key, rename_layout_key, update_layout,
};
use crate::line_id::{AssignedLineId, LineIdGenerator, assign_line_ids};
use crate::merge::{Choice, Merge, merge_scn, merge_text};
use crate::project::{
    Project, ProjectError, SourceFile, ensure_inside_root as check_inside_root, load_project,
    parse_entry_type, scn_paths, without_bom, write_source,
};
use crate::projectedit::{SettingEdit, edit_project_toml};
use crate::provenance::{
    AI, AI_EDITED, HUMAN, PROVENANCE_FILE, Record, append_provenance, edited_ai_fields,
    edited_ai_lines, effective_production_origin, is_field_file, is_production_file,
    moved_field_records, now as provenance_now, preflight_provenance_writable,
    production_value_hash, read_provenance, reset_field_records,
};
use crate::rename::{RenameTarget, plan_rename};
use crate::scaffold::CONCEPT_TEMPLATE;
use crate::sema::{Resolution, resolve_character_in};
use crate::synopsis::{
    PLOT_DIR, Synopses, is_plot_path, new_synopsis_file, new_synopsis_text, read_synopses,
};
use crate::typedef::{TypeEdit, TypeSource, edit_type, retitle_type};
use crate::vardecl::{add_decl, set_decl_field};

/// 開いている作品フォルダ。
pub struct Workspace {
    /// 開いたときに渡されたパス。
    root: PathBuf,
    /// 実際のパス（シンボリックリンクを解いたもの）。ファイルの監視の通知のパスと照合する。
    canonical: PathBuf,
    /// 本文のファイルは、保存していない編集を含む今の内容を持つ。
    project: Project,
    /// 本文のファイルの、ディスクの内容（読み込んだか、保存したか、取り込みを決めたときのもの）。
    /// `None` はディスクに無い（外部で消された）。
    disk: BTreeMap<String, Option<String>>,
    /// 保存していない変更があるのに外部で変わったファイルの、外部の内容（まだ取り込みを決めていない）。
    pending: BTreeMap<String, Option<String>>,
    /// 外部で消されて閉じたファイル。アプリにまだ送っていない編集があれば、「自分の変更を残す」で開き直す。
    removed: BTreeSet<String>,
    /// 最後に自分で書いた `layout.json` の内容。監視の通知で、ディスクの内容がこれと同じなら無視する。
    layout_written: Option<String>,
    /// 自分で書いた設定ファイル（設定DBのエントリ、`variables.yaml`）の内容。書いたときに設定を読み直して
    /// いるので、監視の通知で、ディスクの内容がこれと同じなら無視する。
    settings_written: BTreeMap<String, String>,
    /// 名前の変更で、自分で移したエントリの元のパス（監視の通知を無視する。T2-8）。
    moved_away: BTreeSet<String>,
    /// 本文のファイルの、人が直し始めた元の内容（読んだか、書いたか、読み込み直したときの内容）。外部の変更と
    /// 競合して「自分の変更を残す」・マージをしても変えない。出自の記録で、人が直した AI の行を見分ける
    /// （T3-4、D065）。
    base: BTreeMap<String, String>,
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

/// 外部の変更を取り込んだ結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// 何もしない（自分で書いた変更、同じ内容、本文でも設定でもないファイル）。
    None,
    /// 保存していない変更が無いので、読み込み直した。
    Reloaded { file: String, text: String },
    /// 本文のファイルが外部で足された。
    Added { file: String, text: String },
    /// 本文のファイルが外部で消された（保存していない変更は無かった）。
    Removed { file: String },
    /// 保存していない変更があるのに、外部で変わった（`deleted` なら消された）。選ばせる。
    Conflict { file: String, deleted: bool },
    /// 本文のファイルが外部で変わったが、読めない（UTF-8でない、書いている途中など）。取り込まずに通知する。
    Unreadable { file: String },
    /// フロー図の配置（`layout.json`）が変わった（`git pull` など）。アプリは読み直す（D048）。
    Layout,
    /// 設定ファイル（`project.toml`、変数、素材カタログ、設定DB、企画書）が変わったので、設定を読み直した。
    Settings,
    /// アイデアメモ（`ideas/*.md`）が外部で変わった。アプリはメモの一覧を読み直す（T2-6）。
    Ideas,
    /// あらすじ（`plot/*.md`）が外部で変わった。アプリはあらすじを読み直す（T4-36）。
    Plot,
    /// 出自の記録（`ai/provenance.jsonl`）が変わった（外部のエージェントが書き足した、`git pull` など）。
    /// アプリは AI の行のマークを取り直す（T3-4）。
    Provenance,
    /// 外部のAIエージェントの提案（`ai/proposals/*.md`）が変わった。アプリは提案の一覧を読み直す（T3-8）。
    Proposals,
    /// 行コメント（`notes/comments.yaml`）や多言語翻訳（`i18n/*.yaml`）が変わった（T5-15）。
    Notes,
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
    pub file: crate::i18n::TranslationFile,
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
    pub translation_file: crate::i18n::TranslationFile,
}

/// AI 収録演技メモ案の採用リクエスト 1 行分（T6-12、D105）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentAdoptItem {
    pub line_id: String,
    pub text: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub mode: crate::comments::CommentAdoptMode,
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
    pub comments_data: crate::comments::CommentsData,
}

/// AI の項目案を一括採用した結果（T4-39・T4-40、D095・D096）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AdoptEdit {
    /// 書いた（または無変更だった）。変更があれば `changes`・`diffs`・`prior_provenance` を返す。
    Saved {
        text: String,
        changes: Vec<FileChange>,
        diffs: Vec<crate::ai::FieldDiffItem>,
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
    pub proposals: Vec<crate::ai::FieldProposal>,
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
struct PlannedDelete {
    file: String,
    text: String,
    preview: DeletePreview,
    memo: Option<(String, String)>,
}

/// 動かす内容（書く前）。
struct PlannedMove {
    /// 書く章と、書いた後の内容（同じ章なら1つ）。
    texts: Vec<(String, String)>,
    preview: MovePreview,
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
const VARIABLES_FILE: &str = "variables.yaml";

/// `text` の改行を、`current`（今のファイル）の改行にそろえる。画面の入力欄は `\n` で返すため。
fn same_newlines(current: &str, text: &str) -> String {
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
fn chapter_name(name: &str) -> Option<String> {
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

/// 設定ファイル（変われば設定を読み直す）。`bible/` の中はすべて。
const SETTINGS_FILES: [&str; 4] = [
    "project.toml",
    "variables.yaml",
    "assets/catalog.yaml",
    "concept.md",
];

fn error(path: &Path, kind: io::ErrorKind, message: &str) -> ProjectError {
    ProjectError::Write {
        path: path.to_owned(),
        source: io::Error::new(kind, message.to_owned()),
    }
}

fn not_open(path: &Path) -> ProjectError {
    error(path, io::ErrorKind::NotFound, "開いていないファイルです")
}

/// ディスクの本文のファイルを読んだ結果。
enum Disk {
    Text(String),
    /// 無い。
    Missing,
    /// あるが読めない（UTF-8でない、読む権限が無い、書いている途中など）。消されたとは扱わない。
    Unreadable,
}

fn read_disk(path: &Path) -> Disk {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map_or(Disk::Unreadable, Disk::Text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Disk::Missing,
        Err(_) => Disk::Unreadable,
    }
}

impl Workspace {
    /// 作品フォルダを開く。
    pub fn open(root: &Path) -> Result<Self, ProjectError> {
        let project = load_project(root)?;
        let disk = project
            .files
            .iter()
            .map(|f| (f.path.clone(), Some(f.text.clone())))
            .collect();
        let base = project
            .files
            .iter()
            .map(|f| (f.path.clone(), f.text.clone()))
            .collect();
        Ok(Self {
            base,
            root: root.to_owned(),
            canonical: fs::canonicalize(root).unwrap_or_else(|_| root.to_owned()),
            project,
            disk,
            pending: BTreeMap::new(),
            removed: BTreeSet::new(),
            layout_written: None,
            settings_written: BTreeMap::new(),
            moved_away: BTreeSet::new(),
            field_provenance_problem: None,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 今の内容（保存していない編集を含む）。
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// 本文のファイルの今の内容。
    pub fn text(&self, file: &str) -> Option<&str> {
        self.file(file).map(|f| f.text.as_str())
    }

    fn file(&self, file: &str) -> Option<&SourceFile> {
        self.project.files.iter().find(|f| f.path == file)
    }

    /// 保存していない編集を受け取る。知らないファイルなら `false`。
    pub fn set_buffer(&mut self, file: &str, text: &str) -> bool {
        match self.project.files.iter_mut().find(|f| f.path == file) {
            Some(existing) => {
                text.clone_into(&mut existing.text);
                true
            }
            None => false,
        }
    }

    /// 知っているディスクの内容（外部で消されたか、開いていなければ `None`）。
    pub fn disk_text(&self, file: &str) -> Option<&str> {
        self.disk.get(file).and_then(|d| d.as_deref())
    }

    /// 保存していない変更があるか（今の内容がディスクの内容と違うか）。
    pub fn is_dirty(&self, file: &str) -> bool {
        match (self.text(file), self.disk.get(file)) {
            (Some(text), Some(Some(disk))) => text != disk,
            (Some(_), _) => true,
            (None, _) => false,
        }
    }

    /// まだ取り込みを決めていない外部変更（衝突）が残っているか。
    pub fn has_pending_conflict(&self, file: &str) -> bool {
        self.pending.contains_key(file)
    }

    /// 対象章に未保存編集・未解決の外部競合・ディスクとの不一致があるか判定する（T6-11・T6-12、D105）。
    pub fn has_unsaved_or_conflicted_chapter(&self, file: &str) -> bool {
        if self.is_dirty(file) || self.has_pending_conflict(file) {
            return true;
        }
        let Some(current) = self.text(file) else {
            return true;
        };
        match read_disk(&self.root.join(file)) {
            Disk::Text(on_disk) => on_disk != current,
            Disk::Missing | Disk::Unreadable => true,
        }
    }

    /// 本文のファイルを保存する。行IDの無い行に行IDを付けてから書く（D045）。本文の読み方に関わる設定を
    /// 読めないとき（[`Project::has_reading_errors`]）は付けない。足した ` ^ID` のほかは、今の内容のまま書く。
    ///
    /// ディスクの内容が、知っている内容と違えば（まだ取り込んでいない外部の変更があれば）、上に書かずに
    /// 衝突を返す。選ぶ前の外部の内容（`pending`）が残っているときも同じ。「自分の変更を残す」の後なら書ける。
    /// `seen` は、呼び手（アプリの画面）が知っているディスクの内容（消されていれば `None`）。コアが取り込んだ
    /// 外部の変更を、呼び手がまだ受け取っていなければ（通知の途中）、それとも違うので衝突を返す。
    pub fn save(
        &mut self,
        file: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<SaveOutcome, ProjectError> {
        let path = self.root.join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        if let Some(known) = self.disk.get(file)
            && known.as_deref() != seen
        {
            return Ok(SaveOutcome::Conflict {
                deleted: known.is_none(),
            });
        }
        if let Some(on_disk) = self.pending.get(file) {
            return Ok(SaveOutcome::Conflict {
                deleted: on_disk.is_none(),
            });
        }
        let on_disk = match read_disk(&path) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "ディスクの内容がUTF-8で読めない内容に変わっているので、保存していません",
                ));
            }
        };
        if self.disk.get(file) != Some(&on_disk) {
            let deleted = on_disk.is_none();
            self.pending.insert(file.to_owned(), on_disk);
            return Ok(SaveOutcome::Conflict { deleted });
        }
        let (text, assigned) = if self.project.has_reading_errors() {
            (current, Vec::new())
        } else {
            match assign_line_ids(&self.project, generator)
                .into_iter()
                .find(|r| r.path == file)
            {
                Some(result) => (result.text, result.assigned),
                None => (current, Vec::new()),
            }
        };
        write_source(&self.root, file, &text)?;
        self.set_buffer(file, &text);
        // アプリで直して保存した AI の行は、人が直した（`ai-edited`）と記録する（T3-4、D065）。比べるのは、
        // 人が直し始めた元の内容と、外部の内容（自分の変更を残したとき）。
        let before = self.base.get(file).cloned().or_else(|| on_disk.clone());
        let (provenance, provenance_problem) = match &before {
            Some(before) => self.record_edited_ai_lines(before, on_disk.as_deref(), &text),
            None => (Vec::new(), None),
        };
        self.synced(file, &text);
        Ok(SaveOutcome::Saved(Saved {
            text,
            assigned,
            provenance,
            provenance_problem,
        }))
    }

    /// 人が直し始めた元を覚え直す（アプリが覚えていた、通知の途中の競合の元。コアは読み込み直した後の
    /// 内容しか知らないので、そのまま比べると、外部で変わった行を人が直した行と数えてしまう。T3-4）。
    pub fn remember_base(&mut self, file: &str, base: &str) {
        if self.file(file).is_some() {
            self.base.insert(file.to_owned(), base.to_owned());
        }
    }

    /// ディスクと本文がそろった（読んだ、書いた、読み込み直した）。人が直し始める元も、その内容にする。
    fn synced(&mut self, file: &str, text: &str) {
        self.disk.insert(file.to_owned(), Some(text.to_owned()));
        self.base.insert(file.to_owned(), text.to_owned());
    }

    /// 人が直した AI の行（今の出自が `ai`。行をつないだときは残った行）を、`ai-edited` として出自の記録に
    /// 書き足す。`before` は人が直し始めた元、`external` は今のディスクの内容、`after` は書く本文。
    fn record_edited_ai_lines(
        &self,
        before: &str,
        external: Option<&str>,
        after: &str,
    ) -> (Vec<String>, Option<String>) {
        let provenance = match read_provenance(&self.root) {
            Ok(p) => p,
            Err(e) => return (Vec::new(), Some(e.to_string())),
        };
        if provenance.records.is_empty() {
            return (Vec::new(), None);
        }
        let records = edited_ai_lines(
            before,
            external,
            after,
            &self.project.parse_options(),
            &provenance,
            &provenance_now(),
        );
        let ids: Vec<String> = records.iter().map(|r| r.line.clone()).collect();
        match append_provenance(&self.root, &records) {
            Ok(()) => (ids, None),
            Err(e) => (
                Vec::new(),
                Some(format!("{e}（記録できなかった行ID：{}）", ids.join("、"))),
            ),
        }
    }

    /// 作品フォルダの根からの相対パス（区切りは `/`）。作品フォルダの外なら `None`。
    pub fn relative(&self, path: &Path) -> Option<String> {
        // 消されたファイルは解けないので、親のフォルダを解いてから名前をつなぐ。
        let resolved = path
            .parent()
            .and_then(|p| fs::canonicalize(p).ok())
            .zip(path.file_name())
            .map(|(parent, name)| parent.join(name));
        let rel = [Some(path.to_owned()), resolved]
            .into_iter()
            .flatten()
            .find_map(|p| {
                p.strip_prefix(&self.canonical)
                    .or_else(|_| p.strip_prefix(&self.root))
                    .ok()
                    .map(Path::to_path_buf)
            })?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        Some(parts.join("/"))
    }

    /// 外部の変更（ファイルとフォルダの監視の通知）を取り込む。`story/` の下のフォルダの通知（Finder で
    /// フォルダごと動かした、消した、持ち込んだなど。中のファイルの通知が来ないことがある）では、そのフォルダの
    /// 下の、知っている章とディスクの章をすべて調べる（T2-10、D061）。
    pub fn external_changes(&mut self, path: &Path) -> Vec<Change> {
        if let Some(rel) = self.relative(path) {
            let parts: Vec<&str> = rel.split('/').collect();
            let folder = parts.first() == Some(&"story")
                && !rel.ends_with(".scn")
                && !parts.iter().any(|p| p.starts_with('.'))
                && !path.is_file();
            if folder {
                let prefix = format!("{rel}/");
                let mut files: BTreeSet<String> = self
                    .project
                    .files
                    .iter()
                    .map(|f| f.path.clone())
                    .filter(|p| p.starts_with(&prefix))
                    .collect();
                if path.is_dir() {
                    let (found, _) = scn_paths(path);
                    files.extend(found.iter().filter_map(|p| self.relative(p)));
                }
                return files
                    .iter()
                    .map(|file| self.story_change(file))
                    .filter(|change| *change != Change::None)
                    .collect();
            }
        }
        match self.external_change(path) {
            Change::None => Vec::new(),
            change => vec![change],
        }
    }

    /// 提案を採用する（T3-8、D069）：今の本文に当て（採用できる行だけを、字下げと行IDを残して置き換える）、保存し、
    /// 置き換えた行の出自を `ai`（タスクとモデル）として書き足す。人の行を直接書き換えないために、採用は人の操作
    /// （アプリのボタン）からだけ呼ぶ。外部の変更と競合していれば、本文を戻して採用しない。
    ///
    /// Wave 1（T6-06、D103）：採用前にプロジェクト全体の意味検証（新規 `E*`・`W602`・`W202`・意図しない辺変更の拒否）と
    /// fail-closed な出自読み込みを行い、出自追記に失敗した場合は本文ファイルとバッファを元へロールバックする。
    pub fn adopt_proposals(
        &mut self,
        file: &str,
        proposals: &[crate::ai::Proposal],
        task: &str,
        model: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<Adopted, ProjectError> {
        let path = self.root.join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let base_ir = crate::analyze(&self.project);
        // 本文全体で見て採用できない行ID（ほかの章との行IDの重なり、複数行の台詞）。
        let ids: Vec<&str> = proposals.iter().map(|p| p.line.as_str()).collect();
        let blocked = crate::ai::project_blocks(&self.project, &base_ir, &ids);
        let options = self.project.parse_options();
        let mut applied = crate::ai::apply_proposals(&current, proposals, &blocked, &options);
        if applied.applied.is_empty() {
            return Ok(Adopted {
                saved: None,
                conflict: None,
                applied: Vec::new(),
                skipped: applied.skipped,
                prior_provenance: Vec::new(),
            });
        }
        // 採用前にプロジェクト全体を再解析し、新規エラー・未宣言変数・話者不能・意図しない辺変化を拒否する（T6-06、D103）。
        if let Some(reason) =
            proposal_semantic_problem(&self.project, &base_ir, file, &applied.text)
        {
            for line_id in applied.applied {
                applied.skipped.push((line_id, reason.clone()));
            }
            return Ok(Adopted {
                saved: None,
                conflict: None,
                applied: Vec::new(),
                skipped: applied.skipped,
                prior_provenance: Vec::new(),
            });
        }
        // 保存・出自追記の前に、各行の現在の出自を fail-closed でスナップショットしておく（Undo 時の正確な復元用）。
        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため採用できません",
            ));
        }
        let prov = read_provenance(&self.root)?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に採用できません",
            ));
        }
        let latest = prov.latest();
        let prior_provenance: Vec<PriorLineProvenance> = applied
            .applied
            .iter()
            .map(|line| match latest.get(line.as_str()) {
                Some(rec) => PriorLineProvenance {
                    line: line.clone(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                },
                None => PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                },
            })
            .collect();

        let disk_before = self.disk_text(file).map(str::to_owned);
        self.set_buffer(file, &applied.text);
        // 書けなかったときも、採用した本文をワークスペースに残さない（エディタは元のまま）。
        let outcome = match self.save(file, seen, generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, &current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, &current);
                Ok(Adopted {
                    saved: None,
                    conflict: Some(deleted),
                    applied: Vec::new(),
                    skipped: applied.skipped,
                    prior_provenance: Vec::new(),
                })
            }
            SaveOutcome::Saved(saved) => {
                let at = provenance_now();
                let records: Vec<Record> = applied
                    .applied
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if let Err(e) = append_provenance(&self.root, &records) {
                    let rollback_disk = disk_before.as_deref().unwrap_or(&current);
                    if let Err(rb_err) =
                        safe_rollback_write(&self.root, file, &saved.text, rollback_disk)
                    {
                        return Err(ProjectError::Refused(format!(
                            "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                        )));
                    }
                    self.synced(file, rollback_disk);
                    self.set_buffer(file, &current);
                    return Err(e);
                }
                Ok(Adopted {
                    saved: Some(saved),
                    conflict: None,
                    applied: applied.applied,
                    skipped: applied.skipped,
                    prior_provenance,
                })
            }
        }
    }

    /// スタブ下書きリファインの置換（T6-05、D103）：初回書き込み時のスタブ原文 `stub_before_text` を基準に
    /// 新しい下書き本文を差し込み、`expected_current_text`・`expected_written_ids` の完全一致・未保存編集なし・
    /// 辺構造無変更・新規エラーなしを検証したうえで原子的に置き換える。直前のバージョン復元用の `FileChange` と
    /// 削除・新規双方の `PriorLineProvenance` を返す。
    #[allow(clippy::too_many_arguments)]
    pub fn replace_ai_draft(
        &mut self,
        file: &str,
        scene: &str,
        stub_before_text: &str,
        expected_current_text: &str,
        expected_written_ids: &[String],
        body: &[String],
        task: &str,
        model: &str,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftReplaced, ProjectError> {
        use crate::ai::{draft_into_scene, is_stub, line_ids_in, scene_range, with_line_ids};
        let path = self.root.join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let refuse = |reason: String| DraftReplaced {
            saved: None,
            conflict: None,
            refused: Some(reason),
            ids: Vec::new(),
            changes: Vec::new(),
            prior_provenance: Vec::new(),
        };
        if self.is_dirty(file) || self.pending.contains_key(file) {
            return Ok(refuse(
                "この章には保存していない変更があります。保存してから置き換えてください（またはコピーして反映してください）"
                    .to_owned(),
            ));
        }
        match read_disk(&path) {
            Disk::Missing => {
                return Ok(DraftReplaced {
                    saved: None,
                    conflict: Some(true),
                    refused: None,
                    ids: Vec::new(),
                    changes: Vec::new(),
                    prior_provenance: Vec::new(),
                });
            }
            Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => {}
            _ => {
                return Ok(DraftReplaced {
                    saved: None,
                    conflict: Some(false),
                    refused: None,
                    ids: Vec::new(),
                    changes: Vec::new(),
                    prior_provenance: Vec::new(),
                });
            }
        }
        if current != expected_current_text {
            return Ok(refuse(
                "直前の下書きから本文が編集されているため上書きしません（コピーして反映してください）"
                    .to_owned(),
            ));
        }
        if self.project.has_reading_errors() {
            return Ok(refuse(
                "project.toml の本文の読み方の設定を読めないので、行IDを付けられず、置き換えません"
                    .to_owned(),
            ));
        }
        if expected_written_ids.is_empty() {
            return Ok(refuse(
                "直前の下書きの行ID情報が無いため安全に置き換えられません".to_owned(),
            ));
        }
        let mut unique_expected = BTreeSet::new();
        for id in expected_written_ids {
            if id.is_empty() || !unique_expected.insert(id.as_str()) {
                return Ok(refuse(
                    "直前の下書きの行ID一覧が不正なため置き換えません".to_owned(),
                ));
            }
        }

        let cur_ir = crate::analyze(&self.project);
        let cur_scene_count = cur_ir.scenes.iter().filter(|s| s.id == scene).count();
        if cur_scene_count != 1 {
            return Ok(refuse(format!(
                "シーン {scene} が一意に定まらないため置き換えません"
            )));
        }
        let Some((cur_scene_file, cur_start, cur_end)) = scene_range(&self.project, &cur_ir, scene)
        else {
            return Ok(refuse(format!("シーン {scene} がありません")));
        };
        if cur_scene_file != file {
            return Ok(refuse(format!("シーン {scene} は {file} にありません")));
        }

        // 元の下書き行IDがすべて対象シーンに一意に存在することを検証する。
        let cur_index = crate::index::build_index(&self.project, &cur_ir);
        for id in expected_written_ids {
            let matches: Vec<_> = cur_index
                .line_ids
                .iter()
                .filter(|entry| entry.id == *id)
                .collect();
            if matches.len() != 1
                || matches
                    .first()
                    .is_none_or(|m| m.location.file != file || m.location.scene != scene)
            {
                return Ok(refuse(format!(
                    "直前の下書きの行ID ^{id} がシーン {scene} で一致しないため置き換えません（コピーして反映してください）"
                )));
            }
        }

        // `stub_before_text` から対象シーンのスタブ原文を取り出し、スタブ適合性を検証する。
        let mut stub_project = self.project.clone();
        if let Some(f) = stub_project.files.iter_mut().find(|f| f.path == file) {
            f.text = stub_before_text.to_owned();
        }
        let stub_ir = crate::analyze(&stub_project);
        let stub_scene_count = stub_ir.scenes.iter().filter(|s| s.id == scene).count();
        if stub_scene_count != 1 {
            return Ok(refuse(format!(
                "元のスタブにシーン {scene} が一意に存在しないため置き換えません"
            )));
        }
        let Some((stub_scene_file, stub_start, stub_end)) =
            scene_range(&stub_project, &stub_ir, scene)
        else {
            return Ok(refuse(format!(
                "元のスタブからシーン {scene} の範囲を読めません"
            )));
        };
        if stub_scene_file != file || !is_stub(&stub_ir, scene) {
            return Ok(refuse(format!(
                "元のスナップショットのシーン {scene} がスタブ状態ではないため置き換えません"
            )));
        }
        let Some(stub_scene_text) = stub_before_text.get(stub_start..stub_end) else {
            return Ok(refuse("元のスタブの範囲を読めません".to_owned()));
        };
        let Some(cur_scene_text) = current.get(cur_start..cur_end) else {
            return Ok(refuse("現在のシーンの範囲を読めません".to_owned()));
        };
        // 対象シーン内の現行行ID集合が「元のスタブの行ID ∪ 直前下書きの行ID」と完全一致することを検証する
        // （人手で書き足された行や未把握の行を巻き込んで消さないため）。
        let stub_scene_ids: BTreeSet<String> = line_ids_in(stub_scene_text).into_iter().collect();
        if expected_written_ids
            .iter()
            .any(|id| stub_scene_ids.contains(id))
        {
            return Ok(refuse(
                "元のスタブに含まれていた行IDは下書き置換の対象にできません".to_owned(),
            ));
        }
        let mut expected_scene_ids = stub_scene_ids;
        expected_scene_ids.extend(expected_written_ids.iter().cloned());
        let cur_scene_ids: BTreeSet<String> = line_ids_in(cur_scene_text).into_iter().collect();
        if cur_scene_ids != expected_scene_ids {
            return Ok(refuse(
                "対象シーンの行構成が直前の下書きと一致しないため上書きしません（コピーして反映してください）"
                    .to_owned(),
            ));
        }
        let drafted = match draft_into_scene(stub_scene_text, body) {
            Ok(d) => d,
            Err(reason) => return Ok(refuse(reason)),
        };
        if line_ids_in(&drafted.text) != line_ids_in(stub_scene_text) {
            return Ok(refuse("下書きに既存の行IDが入っています".to_owned()));
        }
        let new_text = format!(
            "{}{}{}",
            current.get(..cur_start).unwrap_or_default(),
            drafted.text,
            current.get(cur_end..).unwrap_or_default()
        );
        let range = (
            cur_start + drafted.inserted.0,
            cur_start + drafted.inserted.1,
        );

        // 差し込み後もシーンの流れ（辺）とエラー数が悪化しないことを検証する。
        let scene_edges = |ir: &crate::Ir| {
            ir.edges
                .iter()
                .filter(|e| e.from == scene)
                .map(|e| {
                    (
                        e.to.clone(),
                        e.kind,
                        e.via,
                        e.label.clone(),
                        e.cond_text.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let mut trial = self.project.clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = new_text.clone();
        }
        let trial_ir = crate::analyze(&trial);
        if scene_edges(&trial_ir) != scene_edges(&cur_ir) {
            return Ok(refuse(
                "置き換えるとシーンの流れ（ジャンプ・選択肢・条件）が変わるため置き換えません"
                    .to_owned(),
            ));
        }
        if let Some(reason) = more_errors(&self.project, file, &new_text) {
            return Ok(refuse(reason));
        }

        // 出自を fail-closed で読み取り、Undo 復元用スナップショットを構築する。
        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため置き換えられません",
            ));
        }
        let prov = read_provenance(&self.root)?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に置き換えられません",
            ));
        }

        // `self.project` には `expected_written_ids` が含まれているため、新しい行IDは旧IDと重複しない。
        let latest = prov.latest();
        // 直前下書きの行がすべて未編集の AI 出自であることを検証する（人手編集済みの行を消さないため）。
        for id in expected_written_ids {
            if !latest.get(id.as_str()).is_some_and(|rec| rec.origin == AI) {
                return Ok(refuse(format!(
                    "行 ^{id} は直前の AI 下書きのままではないため上書きしません（コピーして反映してください）"
                )));
            }
        }
        let (with_ids, new_ids) = with_line_ids(&self.project, file, &new_text, range, generator);
        let mut prior_provenance: Vec<PriorLineProvenance> = expected_written_ids
            .iter()
            .map(|line| match latest.get(line.as_str()) {
                Some(rec) => PriorLineProvenance {
                    line: line.clone(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                },
                None => PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                },
            })
            .collect();
        for line in &new_ids {
            prior_provenance.push(PriorLineProvenance {
                line: line.clone(),
                origin: None,
                task: String::new(),
                model: String::new(),
            });
        }

        self.set_buffer(file, &with_ids);
        let outcome = match self.save(file, Some(&current), generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, &current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, &current);
                Ok(DraftReplaced {
                    saved: None,
                    conflict: Some(deleted),
                    refused: None,
                    ids: Vec::new(),
                    changes: Vec::new(),
                    prior_provenance: Vec::new(),
                })
            }
            SaveOutcome::Saved(saved) => {
                let at = provenance_now();
                let records: Vec<Record> = new_ids
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if !records.is_empty()
                    && let Err(e) = append_provenance(&self.root, &records)
                {
                    if let Err(rb_err) =
                        safe_rollback_write(&self.root, file, &saved.text, &current)
                    {
                        return Err(ProjectError::Refused(format!(
                            "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                        )));
                    }
                    self.synced(file, &current);
                    self.set_buffer(file, &current);
                    return Err(e);
                }
                let changes = vec![FileChange {
                    path: file.to_owned(),
                    before: Some(current),
                    after: Some(saved.text.clone()),
                }];
                Ok(DraftReplaced {
                    saved: Some(saved),
                    conflict: None,
                    refused: None,
                    ids: new_ids,
                    changes,
                    prior_provenance,
                })
            }
        }
    }

    /// W406（全角記号誤入力）を確定的に 1 クリック修正する（LLM 不要。T6-06、D103）。
    pub fn apply_w406_quickfix(
        &mut self,
        file: &str,
        span: crate::Span,
        mode: W406QuickfixMode,
        expected_text: &str,
    ) -> Result<QuickfixApplied, ProjectError> {
        let path = self.root.join(file);
        self.check_clean_chapter(file)?;
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        if current != expected_text {
            return Err(ProjectError::Refused(
                "本文が変わっているため W406 修正を適用しませんでした".to_owned(),
            ));
        }
        let ir = crate::analyze(&self.project);
        let has_w406 = ir
            .diagnostics
            .iter()
            .any(|d| d.file == file && d.code == "W406" && d.span == span);
        if !has_w406 {
            return Err(ProjectError::Refused(
                "指定位置に W406（全角記号誤入力）の診断が見つかりません".to_owned(),
            ));
        }
        let Some(symbol) = current.get(span.start..span.end) else {
            return Err(ProjectError::Refused(
                "W406 の対象範囲を本文から読めません".to_owned(),
            ));
        };
        let after = current.get(span.end..).unwrap_or_default();
        let next = match mode {
            W406QuickfixMode::Halfwidth => {
                let next_char = after.chars().next();
                let Some((insert, consume)) =
                    crate::ai::w406_halfwidth_replacement(symbol, next_char)
                else {
                    return Err(ProjectError::Refused(
                        "半角へ変換できない記号です".to_owned(),
                    ));
                };
                format!(
                    "{}{insert}{}",
                    current.get(..span.start).unwrap_or_default(),
                    after.get(consume..).unwrap_or_default()
                )
            }
            W406QuickfixMode::Escape => format!(
                "{}\\{symbol}{after}",
                current.get(..span.start).unwrap_or_default()
            ),
        };
        self.write_chapter(file, &next)?;
        Ok(QuickfixApplied {
            file: file.to_owned(),
            text: next.clone(),
            changes: vec![FileChange {
                path: file.to_owned(),
                before: Some(current),
                after: Some(next),
            }],
        })
    }

    /// 生成の下書きをスタブのシーンに書き込む（T3-9、D070）：本文の行を差し込み（今ある行は変えない）、メタ情報の
    /// `status` を `ai-draft` にし、差し込んだ行にだけ行IDを付けて保存し、その行の出自を `ai` として書き足す。
    /// スタブでない（台詞か地の文がある）シーン、差し込むとシーンの流れ（ジャンプ・選択肢・条件）が変わる下書きは
    /// 書き込まない。外部の変更と競合したとき・書けなかったときは本文を戻す。
    #[allow(clippy::too_many_arguments)]
    pub fn write_draft(
        &mut self,
        file: &str,
        scene: &str,
        body: &[String],
        task: &str,
        model: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftWritten, ProjectError> {
        use crate::ai::{draft_into_scene, is_stub, line_ids_in, scene_range, with_line_ids};
        let path = self.root.join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let refuse = |reason: String| DraftWritten {
            saved: None,
            conflict: None,
            refused: Some(reason),
            ids: Vec::new(),
        };
        let ir = crate::analyze(&self.project);
        let Some((scene_file, start, end)) = scene_range(&self.project, &ir, scene) else {
            return Ok(refuse(format!("シーン {scene} がありません")));
        };
        if scene_file != file {
            return Ok(refuse(format!("シーン {scene} は {file} にありません")));
        }
        if !is_stub(&ir, scene) {
            return Ok(refuse(format!(
                "シーン {scene} には台詞か地の文があるので、書き込みません（スタブにだけ書き込みます）"
            )));
        }
        if self.project.has_reading_errors() {
            // 本文の読み方の設定を読めないときは行IDを付けない（D042、D045）。下書きの出自を記録できないので書かない。
            return Ok(refuse(
                "project.toml の本文の読み方の設定を読めないので、行IDを付けられず、書き込みません"
                    .to_owned(),
            ));
        }
        let drafted = match current
            .get(start..end)
            .ok_or_else(|| "シーンの範囲を読めません".to_owned())
            .and_then(|scene_text| draft_into_scene(scene_text, body))
        {
            Ok(drafted) => drafted,
            Err(reason) => return Ok(refuse(reason)),
        };
        let new_text = format!(
            "{}{}{}",
            current.get(..start).unwrap_or_default(),
            drafted.text,
            current.get(end..).unwrap_or_default()
        );
        let range = (start + drafted.inserted.0, start + drafted.inserted.1);
        if line_ids_in(&new_text) != line_ids_in(&current) {
            return Ok(refuse("下書きに今ある行IDが入っています".to_owned()));
        }
        // 差し込んでもシーンの流れ（辺）が変わらないことを確認する（閉じていない括弧が後ろの行を飲み込むなど）。
        let edges = |ir: &crate::Ir| {
            ir.edges
                .iter()
                .filter(|e| e.from == scene)
                .map(|e| {
                    (
                        e.to.clone(),
                        e.kind,
                        e.via,
                        e.label.clone(),
                        e.cond_text.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let mut trial = self.project.clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = new_text.clone();
        }
        if edges(&crate::analyze(&trial)) != edges(&ir) {
            return Ok(refuse(
                "下書きを差し込むとシーンの流れ（ジャンプ・選択肢・条件）が変わるので、書き込みません".to_owned(),
            ));
        }
        let (with_ids, ids) = with_line_ids(&self.project, file, &new_text, range, generator);
        self.set_buffer(file, &with_ids);
        let outcome = match self.save(file, seen, generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, &current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, &current);
                Ok(DraftWritten {
                    saved: None,
                    conflict: Some(deleted),
                    refused: None,
                    ids: Vec::new(),
                })
            }
            SaveOutcome::Saved(mut saved) => {
                let at = provenance_now();
                let records: Vec<Record> = ids
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if let Err(e) = append_provenance(&self.root, &records) {
                    saved.provenance_problem = Some(format!(
                        "{e}（下書きの {}行を記録できませんでした）",
                        ids.len()
                    ));
                }
                Ok(DraftWritten {
                    saved: Some(saved),
                    conflict: None,
                    refused: None,
                    ids,
                })
            }
        }
    }

    /// 書き足した本文を保存し、AI が書いた行（`ids`）の出自を `ai` と記録する（T3-10）。外部の変更と競合した
    /// とき・書けなかったとき・出自追記に失敗したときは本文を戻す（T6-06、D103）。
    #[allow(clippy::too_many_arguments)]
    fn save_ai_text(
        &mut self,
        file: &str,
        current: &str,
        text: &str,
        ids: Vec<String>,
        task: &str,
        model: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftWritten, ProjectError> {
        if !ids.is_empty() {
            let prov_path = self.root.join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                ));
            }
            let prov = read_provenance(&self.root)?;
            if !prov.problems.is_empty() {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::InvalidData,
                    "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                ));
            }
        }
        let disk_before = self.disk_text(file).map(str::to_owned);
        self.set_buffer(file, text);
        let outcome = match self.save(file, seen, generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, current);
                Ok(DraftWritten {
                    saved: None,
                    conflict: Some(deleted),
                    refused: None,
                    ids: Vec::new(),
                })
            }
            SaveOutcome::Saved(saved) => {
                let at = provenance_now();
                let records: Vec<Record> = ids
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if !records.is_empty()
                    && let Err(e) = append_provenance(&self.root, &records)
                {
                    let rollback_disk = disk_before.as_deref().unwrap_or(current);
                    if let Err(rb_err) =
                        safe_rollback_write(&self.root, file, &saved.text, rollback_disk)
                    {
                        return Err(ProjectError::Refused(format!(
                            "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                        )));
                    }
                    self.synced(file, rollback_disk);
                    self.set_buffer(file, current);
                    return Err(e);
                }
                Ok(DraftWritten {
                    saved: Some(saved),
                    conflict: None,
                    refused: None,
                    ids,
                })
            }
        }
    }

    /// 既に追記範囲へ行IDを割り当て済みの AI 本文を、既存の先頭領域を 1 バイトも変えずに保存して出自を記録する。
    #[allow(clippy::too_many_arguments)]
    fn save_ai_text_preserving_prefix(
        &mut self,
        file: &str,
        current: &str,
        text: &str,
        ids: Vec<String>,
        task: &str,
        model: &str,
        seen: Option<&str>,
    ) -> Result<DraftWritten, ProjectError> {
        if !ids.is_empty() {
            let prov_path = self.root.join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                ));
            }
            let prov = read_provenance(&self.root)?;
            if !prov.problems.is_empty() {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::InvalidData,
                    "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                ));
            }
        }
        let disk_before = self.disk_text(file).map(str::to_owned);
        let full = self.root.join(file);
        match read_disk(&full) {
            Disk::Text(on_disk) if seen == Some(on_disk.as_str()) => {}
            Disk::Missing => {
                return Ok(DraftWritten {
                    saved: None,
                    conflict: Some(true),
                    refused: None,
                    ids: Vec::new(),
                });
            }
            _ => {
                return Ok(DraftWritten {
                    saved: None,
                    conflict: Some(false),
                    refused: None,
                    ids: Vec::new(),
                });
            }
        }
        write_source(&self.root, file, text)?;
        self.set_buffer(file, text);
        self.synced(file, text);
        let at = provenance_now();
        let records: Vec<Record> = ids
            .iter()
            .map(|line| Record {
                line: line.clone(),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            })
            .collect();
        if !records.is_empty()
            && let Err(e) = append_provenance(&self.root, &records)
        {
            let rollback_disk = disk_before.as_deref().unwrap_or(current);
            if let Err(rb_err) = safe_rollback_write(&self.root, file, text, rollback_disk) {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            self.synced(file, rollback_disk);
            self.set_buffer(file, current);
            return Err(e);
        }
        Ok(DraftWritten {
            saved: Some(Saved {
                text: text.to_owned(),
                assigned: Vec::new(),
                provenance: Vec::new(),
                provenance_problem: None,
            }),
            conflict: None,
            refused: None,
            ids,
        })
    }

    /// AI がシーンを書き足す章を確認する（T3-10）：開いている、保存していない変更もまだ取り込んでいない外部の
    /// 変更も無い。今の本文を返す。だめならその理由。
    fn plot_target(&self, file: &str) -> Result<String, String> {
        let path = self.root.join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(format!("作品フォルダに無い章です：{file}"));
        };
        if self.is_dirty(file) || self.pending.contains_key(file) {
            return Err(
                "この章には保存していない変更があります。保存してから書き足します".to_owned(),
            );
        }
        if self.project.has_reading_errors() {
            return Err(
                "project.toml の本文の読み方の設定を読めないので、行IDを付けられず、書き足しません"
                    .to_owned(),
            );
        }
        match read_disk(&path) {
            Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => Ok(current),
            _ => Err("章が外部で変わっています。取り込んでから書き足します".to_owned()),
        }
    }

    /// 提案ノードを採用する（人の操作。T3-10、D071）：スタブのシーン（`status: ai-draft`）を選択肢を足すシーンの
    /// 章の末尾に足し、そのシーンに選択肢を書き足して（フロー図からの編集と同じ規則）保存する。足した選択肢の行の
    /// 出自を `ai` と記録し、足したシーンと選択肢を足したシーンを検証する。人が書いた行は変えない。
    pub fn adopt_branch(
        &mut self,
        proposal: &crate::ai::BranchProposal,
        task: &str,
        model: &str,
        generator: &mut LineIdGenerator,
    ) -> Result<PlotWritten, ProjectError> {
        let refuse = |file: &str, reason: String| PlotWritten {
            file: file.to_owned(),
            written: DraftWritten {
                saved: None,
                conflict: None,
                refused: Some(reason),
                ids: Vec::new(),
            },
            checks: Vec::new(),
            before_text: None,
            prior_provenance: Vec::new(),
        };
        if !proposal.problems.is_empty() {
            return Ok(refuse("", proposal.problems.join("。")));
        }
        let ir = crate::analyze(&self.project);
        let Some(file) = ir
            .scenes
            .iter()
            .find(|s| s.id == proposal.from)
            .map(|s| s.file.clone())
        else {
            return Ok(refuse("", format!("シーン {} がありません", proposal.from)));
        };
        let current = match self.plot_target(&file) {
            Ok(text) => text,
            Err(reason) => return Ok(refuse(&file, reason)),
        };
        let mut ids_seen = BTreeSet::new();
        for stub in &proposal.stubs {
            if let Err(e) = self.check_new_scene(&file, &stub.id, &stub.title) {
                return Ok(refuse(&file, e.to_string()));
            }
            if !ids_seen.insert(stub.id.as_str()) {
                return Ok(refuse(&file, format!("シーンID {} が2つあります", stub.id)));
            }
        }
        let nl = if current.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut with_stubs = current.clone();
        for stub in &proposal.stubs {
            with_stubs.push_str(&scene_separator(&with_stubs, nl));
            with_stubs.push_str(&crate::ai::skeleton_scene_text(
                &crate::ai::SkeletonScene {
                    id: stub.id.clone(),
                    title: stub.title.trim().to_owned(),
                    summary: stub.summary.clone(),
                    route: None,
                    lines: Vec::new(),
                },
                None,
                nl,
            ));
        }
        let mut trial = self.project.clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = with_stubs.clone();
        }
        let insert = match crate::flowedit::insert_choice(
            &trial,
            &proposal.from,
            &proposal.target,
            &proposal.label,
            &proposal.effects,
        ) {
            Ok(insert) => insert,
            Err(reason) => return Ok(refuse(&file, reason)),
        };
        let (text, ids) =
            crate::ai::with_line_ids(&trial, &file, &insert.text, insert.inserted, generator);
        if let Some(reason) = more_errors(&self.project, &file, &text) {
            return Ok(refuse(&file, reason));
        }
        let seen = self.disk_text(&file).map(str::to_owned);
        let written = self.save_ai_text(
            &file,
            &current,
            &text,
            ids,
            task,
            model,
            seen.as_deref(),
            generator,
        )?;
        let mut scenes = vec![proposal.from.clone()];
        scenes.extend(proposal.stubs.iter().map(|s| s.id.clone()));
        let (checks, before_text, prior_provenance) = if written.saved.is_some() {
            let ir = crate::analyze(&self.project);
            let prior = written
                .ids
                .iter()
                .map(|line| PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                })
                .collect();
            (
                crate::ai::scene_checks(&self.project, &ir, &scenes),
                Some(current),
                prior,
            )
        } else {
            (Vec::new(), None, Vec::new())
        };
        Ok(PlotWritten {
            file,
            written,
            checks,
            before_text,
            prior_provenance,
        })
    }

    /// ルートの骨格を書く（T3-10、D071）：スタブのシーン（見出し、`summary`・`route`・`status: ai-draft`、流れの
    /// 行）を章の末尾に足して保存し、足した行のうち行IDの付く行（選択肢）の出自を `ai` と記録する。今あるシーンは
    /// 変えない。シーンIDが重なる、行き先が無い、足した範囲に誤り（E）が出るなら書かない。
    pub fn write_skeleton(
        &mut self,
        file: &str,
        scenes: &[crate::ai::SkeletonScene],
        route: Option<&str>,
        task: &str,
        model: &str,
        generator: &mut LineIdGenerator,
    ) -> Result<PlotWritten, ProjectError> {
        let refuse = |reason: String| PlotWritten {
            file: file.to_owned(),
            written: DraftWritten {
                saved: None,
                conflict: None,
                refused: Some(reason),
                ids: Vec::new(),
            },
            checks: Vec::new(),
            before_text: None,
            prior_provenance: Vec::new(),
        };
        if scenes.is_empty() {
            return Ok(refuse("足すシーンがありません".to_owned()));
        }
        let current = match self.plot_target(file) {
            Ok(text) => text,
            Err(reason) => return Ok(refuse(reason)),
        };
        let ir = crate::analyze(&self.project);
        let mut problems = Vec::new();
        let mut ids = BTreeSet::new();
        for scene in scenes {
            if !crate::ai::is_scene_id(&scene.id) {
                problems.push(format!("シーンID {} は英数字と _ で書きます", scene.id));
            } else if ir.scenes.iter().any(|s| s.id == scene.id) {
                problems.push(format!("シーンID {} はもう使われています", scene.id));
            } else if !ids.insert(scene.id.as_str()) {
                problems.push(format!("シーンID {} が2つあります", scene.id));
            }
            if scene.title.trim().is_empty()
                || scene.title.contains(['\n', '\r'])
                || scene.title.chars().any(char::is_control)
            {
                problems.push(format!(
                    "シーン {} の題名が空か、改行・制御文字を含んでいます",
                    scene.id
                ));
            }
            if let Some(r) = scene.route.as_deref().or(route)
                && crate::flowedit::meta_value(r).is_err()
            {
                problems.push(format!(
                    "シーン {} のルート名に改行や記号形式の誤りがあります",
                    scene.id
                ));
            }
        }
        for scene in scenes {
            for to in crate::ai::skeleton_targets(scene) {
                if !ids.contains(to.as_str()) && !ir.scenes.iter().any(|s| s.id == to) {
                    problems.push(format!("シーン {} の行き先 {to} がありません", scene.id));
                }
            }
        }
        if !problems.is_empty() {
            return Ok(refuse(problems.join("。")));
        }
        let nl = if current.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut text = current.clone();
        let start = text.len() + scene_separator(&text, nl).len();
        for scene in scenes {
            text.push_str(&scene_separator(&text, nl));
            text.push_str(&crate::ai::skeleton_scene_text(scene, route, nl));
        }
        let mut trial = self.project.clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = text.clone();
        }
        let errors: Vec<String> = crate::analyze(&trial)
            .diagnostics
            .iter()
            .filter(|d| d.file == file && d.span.start >= start && d.code.starts_with('E'))
            .map(|d| format!("{} {}", d.code, d.message))
            .collect();
        if !errors.is_empty() {
            return Ok(refuse(format!(
                "足すシーンに誤りがあるので、書きません：{}",
                errors.join("、")
            )));
        }
        let (text, line_ids) =
            crate::ai::with_line_ids(&trial, file, &text, (start, text.len()), generator);
        let seen = self.disk_text(file).map(str::to_owned);
        // 既存の人が書いた範囲（0..start）へ未採番行IDを書き足して変更しないよう、プレフィックス保持で保存する。
        let written = self.save_ai_text_preserving_prefix(
            file,
            &current,
            &text,
            line_ids,
            task,
            model,
            seen.as_deref(),
        )?;
        let (checks, before_text, prior_provenance) = if written.saved.is_some() {
            let ir = crate::analyze(&self.project);
            let added: Vec<String> = scenes.iter().map(|s| s.id.clone()).collect();
            let prior = written
                .ids
                .iter()
                .map(|line| PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                })
                .collect();
            (
                crate::ai::scene_checks(&self.project, &ir, &added),
                Some(current),
                prior,
            )
        } else {
            (Vec::new(), None, Vec::new())
        };
        Ok(PlotWritten {
            file: file.to_owned(),
            written,
            checks,
            before_text,
            prior_provenance,
        })
    }

    /// シーンのメタ情報の `summary` を書く（同期のずれを採用する人の操作。T3-10、D071）：その1行だけを書き換え
    /// （無ければ足し、メタ情報が無ければ作る）、章を保存する（保存していない変更も一緒に）。`seen` はフロントが
    /// 知っているディスクの内容。
    pub fn set_scene_summary(
        &mut self,
        file: &str,
        scene: &str,
        summary: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftWritten, ProjectError> {
        let refuse = |reason: String| DraftWritten {
            saved: None,
            conflict: None,
            refused: Some(reason),
            ids: Vec::new(),
        };
        let path = self.root.join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let Some(summary) = crate::ideas::summary_line(summary) else {
            return Ok(refuse("要約が空か、メタ情報に書けない形です".to_owned()));
        };
        let ir = crate::analyze(&self.project);
        let Some((scene_file, start, end)) = crate::ai::scene_range(&self.project, &ir, scene)
        else {
            return Ok(refuse(format!("シーン {scene} がありません")));
        };
        if scene_file != file {
            return Ok(refuse(format!("シーン {scene} は {file} にありません")));
        }
        let scene_text = current.get(start..end).unwrap_or_default();
        let replaced = match crate::ai::set_meta_line(scene_text, "summary", &summary) {
            Ok(text) => text,
            Err(reason) => return Ok(refuse(reason)),
        };
        let text = format!(
            "{}{replaced}{}",
            current.get(..start).unwrap_or_default(),
            current.get(end..).unwrap_or_default()
        );
        self.save_ai_text(file, &current, &text, Vec::new(), "", "", seen, generator)
    }

    /// 外部の変更（ファイルの監視の通知）を取り込む。
    pub fn external_change(&mut self, path: &Path) -> Change {
        let Some(rel) = self.relative(path) else {
            return Change::None;
        };
        let parts: Vec<&str> = rel.split('/').collect();
        let hidden = parts.last().is_some_and(|name| name.starts_with('.'));
        if hidden {
            return Change::None;
        }
        match parts.as_slice() {
            // `story/` の下のフォルダの章も（T2-10、D061）。隠しフォルダの中は読まない（上で隠しファイルは除いた）。
            ["story", .., name]
                if name.ends_with(".scn") && !parts.iter().any(|p| p.starts_with('.')) =>
            {
                self.story_change(&rel)
            }
            [LAYOUT_FILE] => {
                let on_disk = fs::read(self.root.join(LAYOUT_FILE)).ok();
                let mine = self.layout_written.as_deref().map(str::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    Change::None
                } else {
                    // 外部で変わった。後で自分の書いた内容に戻されても（取り消しなど）、読み直すように忘れる。
                    self.layout_written = None;
                    Change::Layout
                }
            }
            _ if rel == PROVENANCE_FILE || rel == crate::review::REVIEW_FILE => Change::Provenance,
            ["ai", "proposals", name] if name.ends_with(".md") => Change::Proposals,
            _ if rel == crate::comments::COMMENTS_FILE
                || matches!(parts.as_slice(), [dir, name] if *dir == crate::i18n::I18N_DIR && name.ends_with(".yaml")) =>
            {
                let on_disk = fs::read(self.root.join(&rel)).ok();
                let mine = self.settings_written.get(&rel).map(String::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    return Change::None;
                }
                if on_disk.is_none() && self.moved_away.remove(&rel) {
                    self.settings_written.remove(&rel);
                    return Change::None;
                }
                self.settings_written.remove(&rel);
                self.moved_away.remove(&rel);
                Change::Notes
            }
            _ if is_idea_path(&rel) || is_plot_path(&rel) => {
                let on_disk = fs::read(self.root.join(&rel)).ok();
                let mine = self.settings_written.get(&rel).map(String::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    return Change::None;
                }
                self.settings_written.remove(&rel);
                if is_plot_path(&rel) {
                    Change::Plot
                } else {
                    Change::Ideas
                }
            }
            // AIタスクの定義（`ai/` の直下の `*.yaml`。T3-6）も設定として読み直す。
            _ if SETTINGS_FILES.contains(&rel.as_str())
                || parts.first() == Some(&"bible")
                || matches!(parts.as_slice(), ["ai", name] if name.ends_with(".yaml")) =>
            {
                let on_disk = fs::read(self.root.join(&rel)).ok();
                let mine = self.settings_written.get(&rel).map(String::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    return Change::None;
                }
                if on_disk.is_none() && self.moved_away.contains(&rel) {
                    return Change::None;
                }
                // 外部で変わった。後で自分の書いた内容に戻されても（取り消しなど）、読み直すように忘れる。
                self.settings_written.remove(&rel);
                self.moved_away.remove(&rel);
                match self.reload_settings() {
                    Ok(()) => Change::Settings,
                    Err(_) => Change::None,
                }
            }
            _ => Change::None,
        }
    }

    fn story_change(&mut self, file: &str) -> Change {
        let on_disk = match read_disk(&self.root.join(file)) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Change::Unreadable {
                    file: file.to_owned(),
                };
            }
        };
        if self.file(file).is_none() {
            let Some(text) = on_disk else {
                return Change::None;
            };
            self.insert_file(file, &text);
            return Change::Added {
                file: file.to_owned(),
                text,
            };
        }
        // 自分で書いた内容や、もう通知した内容なら、何もしない。
        if self.disk.get(file) == Some(&on_disk) || self.pending.get(file) == Some(&on_disk) {
            return Change::None;
        }
        if self.is_dirty(file) {
            let deleted = on_disk.is_none();
            self.pending.insert(file.to_owned(), on_disk);
            return Change::Conflict {
                file: file.to_owned(),
                deleted,
            };
        }
        match on_disk {
            Some(text) => {
                self.set_buffer(file, &text);
                self.synced(file, &text);
                Change::Reloaded {
                    file: file.to_owned(),
                    text,
                }
            }
            None => {
                self.remove_file(file);
                Change::Removed {
                    file: file.to_owned(),
                }
            }
        }
    }

    fn insert_file(&mut self, file: &str, text: &str) {
        self.project.files.push(SourceFile {
            path: file.to_owned(),
            text: text.to_owned(),
        });
        self.project.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.synced(file, text);
        self.removed.remove(file);
    }

    /// 外部で消されたファイルを閉じる。
    fn remove_file(&mut self, file: &str) {
        self.project.files.retain(|f| f.path != file);
        self.disk.remove(file);
        self.base.remove(file);
        self.pending.remove(file);
        self.removed.insert(file.to_owned());
    }

    /// 「読み込み直す」：外部の内容にする。外部で消されていれば、ファイルを閉じて `None` を返す。
    /// 開いているファイル（と、外部で消されて閉じたファイル）だけを受け付ける。ほかのパスは読まない
    /// （フロントに任意のパスを読ませない。`.claude/rules/rust.md`）。
    pub fn reload_from_disk(&mut self, file: &str) -> Result<Option<String>, ProjectError> {
        let path = self.root.join(file);
        let on_disk = if let Some(pending) = self.pending.remove(file) {
            pending
        } else if self.file(file).is_some() {
            match read_disk(&path) {
                Disk::Text(text) => Some(text),
                Disk::Missing => None,
                Disk::Unreadable => {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidData,
                        "UTF-8で読めません",
                    ));
                }
            }
        } else if self.removed.contains(file) {
            return Ok(None);
        } else {
            return Err(not_open(&path));
        };
        match on_disk {
            Some(text) => {
                self.set_buffer(file, &text);
                self.synced(file, &text);
                Ok(Some(text))
            }
            None => {
                self.remove_file(file);
                Ok(None)
            }
        }
    }

    /// 「自分の変更を残す」：`text`（保存していない変更）のままにする。同じ外部の内容については、もう聞かない。
    /// 外部で消されていたなら、保存でファイルを作り直す。コアが先に閉じたファイル（アプリにまだ送っていない
    /// 編集があった）は開き直す。ディスクの内容（外部の内容。消されていれば `None`）を返す。
    pub fn keep_mine(&mut self, file: &str, text: &str) -> Result<Option<String>, ProjectError> {
        if let Some(on_disk) = self.pending.remove(file) {
            self.disk.insert(file.to_owned(), on_disk);
        }
        if !self.set_buffer(file, text) {
            if !self.removed.remove(file) {
                return Err(not_open(&self.root.join(file)));
            }
            self.project.files.push(SourceFile {
                path: file.to_owned(),
                text: text.to_owned(),
            });
            self.project.files.sort_by(|a, b| a.path.cmp(&b.path));
            self.disk.insert(file.to_owned(), None);
        }
        Ok(self.disk.get(file).cloned().flatten())
    }

    /// 設定ファイルを読み直す。本文は今の内容（保存していない編集）のまま。
    pub fn reload_settings(&mut self) -> Result<(), ProjectError> {
        let mut fresh = load_project(&self.root)?;
        fresh.files = std::mem::take(&mut self.project.files);
        self.project = fresh;
        Ok(())
    }

    /// 未登録の話者（W202）を、設定DBのキャラクターとして登録する（T1-8、D047）。キャラクターの型で
    /// [`Workspace::create_entry`] を呼ぶ。
    pub fn register_character(&mut self, id: &str, name: &str) -> Result<String, ProjectError> {
        let type_id = self.project.bible.character_type().to_owned();
        self.create_entry(&type_id, id, name)
    }

    // ---- 設定DBと変数（T1-10、D049） ----

    /// 設定DBのエントリのパス（`bible/entries/<型>/<名前>.md`）を確認する。ほかのパスは読み書きしない
    /// （フロントに任意のパスを読ませない。`.claude/rules/rust.md`）。
    /// フォームとソースで書き換える文書（設定DBのエントリ、企画書、アイデアメモ）のパス。
    fn entry_path(&self, file: &str) -> Result<PathBuf, ProjectError> {
        let parts: Vec<&str> = file.split('/').collect();
        let safe = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.contains('\\');
        match parts.as_slice() {
            ["bible", "entries", type_id, name]
                if safe(type_id) && safe(name) && name.ends_with(".md") =>
            {
                Ok(self.root.join(file))
            }
            [CONCEPT_FILE] => Ok(self.root.join(file)),
            _ if is_idea_path(file) => Ok(self.root.join(file)),
            _ => Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "設定DBのエントリ、企画書、アイデアメモのパスではありません",
            )),
        }
    }

    /// ディスクの内容を読む。無ければ（外部で消された）エラー。
    fn read_settings_file(&self, path: &Path) -> Result<String, ProjectError> {
        match read_disk(path) {
            Disk::Text(text) => Ok(text),
            Disk::Missing => Err(error(
                path,
                io::ErrorKind::NotFound,
                "ファイルがありません（外部で消されたかもしれません）",
            )),
            Disk::Unreadable => Err(error(path, io::ErrorKind::InvalidData, "UTF-8で読めません")),
        }
    }

    /// 設定ファイルを書き、覚えて（監視の通知を無視するため）、設定を読み直す。アイデアメモは設定ではない
    /// ので、読み直さない。
    fn write_settings_file(&mut self, file: &str, text: &str) -> Result<(), ProjectError> {
        self.ensure_inside_root(&self.root.join(file))?;
        write_source(&self.root, file, text)?;
        self.settings_written
            .insert(file.to_owned(), text.to_owned());
        if is_idea_path(file) || is_plot_path(file) {
            return Ok(());
        }
        self.reload_settings()
    }

    /// 書き込み先パスがシンボリックリンク経由で作品フォルダの外に出ていないか確認する（fail-closed。T4-39・T4-40）。
    fn ensure_inside_root(&self, path: &Path) -> Result<(), ProjectError> {
        check_inside_root(&self.root, path)
    }

    /// 人が企画書かエントリを書いた後に、直した AI の項目を記録する（T4-3）。書けなかったら、わけを
    /// [`Self::take_field_provenance_problem`] で受け取れるようにする（書いた内容は残す）。
    fn record_edited_ai_fields(&mut self, file: &str, before: &str, after: &str) {
        if !is_field_file(file) {
            return;
        }
        let result = read_provenance(&self.root).and_then(|provenance| {
            let records = edited_ai_fields(file, before, after, &provenance, &provenance_now());
            append_provenance(&self.root, &records)
        });
        self.field_provenance_problem = result.err().map(|e| e.to_string());
    }

    /// 企画書の下書きを書き込まず、全項目を人が確認・採用する案（`proposals`）として組み立てる（T6-04、D102）。
    pub fn preview_concept_draft(
        &self,
        draft: &crate::ai::ConceptDraft,
    ) -> Result<FieldsWritten, ProjectError> {
        let path = self.root.join(CONCEPT_FILE);
        let current = match read_disk(&path) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "企画書をUTF-8で読めません",
                ));
            }
        };
        let plan = crate::ai::plan_concept_proposals(CONCEPT_FILE, current.as_deref(), draft)
            .map_err(|message| error(&path, io::ErrorKind::InvalidData, &message))?;
        Ok(FieldsWritten {
            file: CONCEPT_FILE.to_owned(),
            text: current.unwrap_or_default(),
            written: Vec::new(),
            proposals: plan.proposals,
            notes: plan.notes,
            provenance_problem: None,
        })
    }

    /// 設定の下書きを書き込まず、既存エントリは全項目を案（`proposals`）に、新規エントリは作成候補リストとして返す（T6-04、D102）。
    pub fn preview_entries_draft(
        &self,
        draft: &crate::ai::EntriesDraft,
        only: Option<&str>,
    ) -> Result<(EntriesWritten, Vec<crate::ai::EntryDraft>), ProjectError> {
        let mut out = EntriesWritten::default();
        let mut pending_new = Vec::new();
        for entry in &draft.entries {
            let label = format!("{}（{}）", entry.id, entry.type_id);
            let existing = self
                .project
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == entry.type_id && e.id == entry.id)
                .map(|e| e.path.clone());
            let target = existing
                .clone()
                .unwrap_or_else(|| format!("bible/entries/{}/{}.md", entry.type_id, entry.id));
            if only.is_some_and(|only| only != target) {
                out.notes.push(format!(
                    "{label} は対象のエントリではないので、案に含めませんでした"
                ));
                continue;
            }
            if let Some(path) = existing {
                let current = match self
                    .entry_path(&path)
                    .and_then(|abs| self.read_settings_file(&abs))
                {
                    Ok(text) => text,
                    Err(e) => {
                        out.notes.push(format!("{label} を読めません：{e}"));
                        continue;
                    }
                };
                let plan =
                    match crate::ai::plan_entry_proposals(&self.project, &path, &current, entry) {
                        Ok(plan) => plan,
                        Err(message) => {
                            out.notes.push(message);
                            continue;
                        }
                    };
                out.files.push(FieldsWritten {
                    file: path,
                    text: current,
                    written: Vec::new(),
                    proposals: plan.proposals,
                    notes: plan.notes,
                    provenance_problem: None,
                });
                continue;
            }
            if let Some(name) = crate::ai::character_overlap(&self.project, entry) {
                out.notes.push(format!(
                    "{label}「{}」は、今あるキャラクターと「{name}」が重なるので作成候補から省きました",
                    entry.name
                ));
                continue;
            }
            if let Err(e) = self.check_new_entry(&entry.type_id, &entry.id, &entry.name, false) {
                out.notes.push(format!("{label} を作れません：{e}"));
                continue;
            }
            pending_new.push(entry.clone());
        }
        Ok((out, pending_new))
    }

    /// 企画書の下書き（T4-4）を書く：空いている項目と、ひな形のままの本文にだけ書き、値のある項目は提案にする
    /// （[`crate::ai::plan_concept_write`]）。企画書が無ければ、ひな形で作ってから書く。書いた項目の出自を `ai` と
    /// 記録する。読めない企画書（フロントマターが YAML として読めない）には書かない。
    pub fn write_concept_draft(
        &mut self,
        draft: &crate::ai::ConceptDraft,
        task: &str,
        model: &str,
    ) -> Result<FieldsWritten, ProjectError> {
        let path = self.root.join(CONCEPT_FILE);
        let current = match read_disk(&path) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "企画書をUTF-8で読めません",
                ));
            }
        };
        let plan = crate::ai::plan_concept_write(CONCEPT_FILE, current.as_deref(), draft)
            .map_err(|message| error(&path, io::ErrorKind::InvalidData, &message))?;
        let mut provenance_problem = None;
        let text = if plan.written.is_empty() {
            current.unwrap_or_default()
        } else {
            self.write_settings_file(CONCEPT_FILE, &plan.text)?;
            if current.is_none() {
                self.reset_stale_fields(CONCEPT_FILE);
            }
            provenance_problem = self
                .record_ai_fields(CONCEPT_FILE, &plan.written, task, model)
                .err();
            plan.text
        };
        Ok(FieldsWritten {
            file: CONCEPT_FILE.to_owned(),
            text,
            written: plan.written,
            proposals: plan.proposals,
            notes: plan.notes,
            provenance_problem,
        })
    }

    /// 設定の下書き（T4-5）を書く：足りないエントリを `status: ai-draft` で作り、今あるエントリは空いている項目と
    /// 空の本文にだけ書き、値のある項目は案にする。書いた項目の出自を `ai` と記録する。`only` があれば、その
    /// エントリにだけ書く（新しいエントリは作らない）。
    pub fn write_entries_draft(
        &mut self,
        draft: &crate::ai::EntriesDraft,
        task: &str,
        model: &str,
        only: Option<&str>,
    ) -> Result<EntriesWritten, ProjectError> {
        let mut out = EntriesWritten::default();
        let mut problems: Vec<String> = Vec::new();
        for entry in &draft.entries {
            let label = format!("{}（{}）", entry.id, entry.type_id);
            let existing = self
                .project
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == entry.type_id && e.id == entry.id)
                .map(|e| e.path.clone());
            let target = existing
                .clone()
                .unwrap_or_else(|| format!("bible/entries/{}/{}.md", entry.type_id, entry.id));
            if only.is_some_and(|only| only != target) {
                out.notes.push(format!(
                    "{label} は対象のエントリではないので、書きませんでした"
                ));
                continue;
            }
            if let Some(path) = existing {
                let current = match self
                    .entry_path(&path)
                    .and_then(|abs| self.read_settings_file(&abs))
                {
                    Ok(text) => text,
                    Err(e) => {
                        out.notes.push(format!("{label} を読めません：{e}"));
                        continue;
                    }
                };
                let plan = match crate::ai::plan_entry_write(&self.project, &path, &current, entry)
                {
                    Ok(plan) => plan,
                    Err(message) => {
                        out.notes.push(message);
                        continue;
                    }
                };
                let text = if plan.written.is_empty() {
                    current
                } else {
                    // 書けなければ、そのエントリだけ飛ばして続ける（作ったエントリを失わない）。
                    if let Err(e) = self.write_settings_file(&path, &plan.text) {
                        out.notes.push(format!("{label} に書けませんでした：{e}"));
                        continue;
                    }
                    if let Err(e) = self.record_ai_fields(&path, &plan.written, task, model) {
                        problems.push(e);
                    }
                    plan.text
                };
                out.files.push(FieldsWritten {
                    file: path,
                    text,
                    written: plan.written,
                    proposals: plan.proposals,
                    notes: plan.notes,
                    provenance_problem: None,
                });
                continue;
            }
            if let Some(name) = crate::ai::character_overlap(&self.project, entry) {
                out.notes.push(format!(
                    "{label}「{}」は、今あるキャラクターと「{name}」が重なるので作りませんでした（人が書いた台詞の話者が決まらなくなるため）",
                    entry.name
                ));
                continue;
            }
            let file = match self.check_new_entry(&entry.type_id, &entry.id, &entry.name, false) {
                Ok(file) => file,
                Err(e) => {
                    out.notes.push(format!("{label} を作れません：{e}"));
                    continue;
                }
            };
            let (text, written) = match crate::ai::new_entry_text(&self.project, entry) {
                Ok(made) => made,
                Err(message) => {
                    out.notes.push(format!("{label} を作れません：{message}"));
                    continue;
                }
            };
            let folder = self.root.join(format!("bible/entries/{}", entry.type_id));
            let made = fs::create_dir_all(&folder)
                .map_err(|e| format!("{}：{e}", folder.display()))
                .and_then(|()| {
                    self.write_settings_file(&file, &text)
                        .map_err(|e| e.to_string())
                });
            if let Err(e) = made {
                out.notes.push(format!("{label} を作れませんでした：{e}"));
                continue;
            }
            self.reset_stale_fields(&file);
            if let Some(problem) = self.field_provenance_problem.take() {
                problems.push(problem);
            }
            if let Err(e) = self.record_ai_fields(&file, &written, task, model) {
                problems.push(e);
            }
            out.created.push(file.clone());
            out.files.push(FieldsWritten {
                file,
                text,
                written,
                proposals: Vec::new(),
                notes: Vec::new(),
                provenance_problem: None,
            });
        }
        out.provenance_problem = problems.first().cloned();
        Ok(out)
    }

    /// AI の下書きの項目の案を採用し、Undo 用の `FileChange` と直前出自も返す（T6-06、D103）。
    /// 出自の読み込みは fail-closed、出自追記に失敗した場合はファイルをロールバックしてエラーを返す。
    pub fn adopt_field_proposal_with_undo(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<AdoptEdit, ProjectError> {
        if !is_field_file(file) {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let mut created_concept = false;
        let current = match self.read_settings_file(&path) {
            Ok(text) => text,
            Err(ProjectError::Io { source, .. } | ProjectError::Write { source, .. })
                if file == CONCEPT_FILE
                    && source.kind() == io::ErrorKind::NotFound
                    && seen.is_empty() =>
            {
                created_concept = true;
                crate::scaffold::CONCEPT_TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        if !created_concept && seen.is_empty() {
            return Ok(AdoptEdit::Conflict { text: current });
        }
        if !created_concept && has_unterminated_front(&current) {
            return Ok(AdoptEdit::Unsupported {
                message: "フロントマターに閉じの `---` が無いため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let body = key == crate::provenance::BODY_KEY;
        if !created_concept && current != seen {
            let changed = if body {
                body_of(&current) != body_of(seen)
            } else {
                let at = |text: &str| front_fields(text).ok().and_then(|f| f.get(key).cloned());
                at(&current) != at(seen)
            };
            if changed {
                return Ok(AdoptEdit::Conflict { text: current });
            }
        }
        let text = if body {
            let Some(body) = value.as_str() else {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "本文の案が文字列ではありません",
                ));
            };
            set_body(&current, body)
        } else {
            match set_field(&current, key, value) {
                Ok(text) => text,
                Err(e) => {
                    return Ok(AdoptEdit::Unsupported {
                        message: e.to_string(),
                    });
                }
            }
        };

        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため採用できません",
            ));
        }
        let prov = read_provenance(&self.root)?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に採用できません",
            ));
        }
        let latest = prov.latest_fields();
        let prior_provenance = vec![if created_concept {
            PriorFieldProvenance {
                file: file.to_owned(),
                key: key.to_owned(),
                ..PriorFieldProvenance::default()
            }
        } else {
            match latest.get(&(file, key)) {
                Some(rec) => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.to_owned(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                },
                None => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.to_owned(),
                    ..PriorFieldProvenance::default()
                },
            }
        }];
        let before_val = if body {
            let b = body_of(&current).replace("\r\n", "\n");
            (!b.trim().is_empty()).then(|| serde_json::Value::String(b.trim().to_owned()))
        } else {
            front_fields(&current)
                .ok()
                .and_then(|m| m.get(key).cloned())
        };
        let after_val = if body {
            let a = body_of(&text).replace("\r\n", "\n");
            (!a.trim().is_empty()).then(|| serde_json::Value::String(a.trim().to_owned()))
        } else {
            front_fields(&text).ok().and_then(|m| m.get(key).cloned())
        };
        if !created_concept && before_val == after_val {
            return Ok(AdoptEdit::Saved {
                text: current,
                changes: Vec::new(),
                diffs: Vec::new(),
                prior_provenance: Vec::new(),
            });
        }
        let diffs = vec![crate::ai::FieldDiffItem {
            key: key.to_owned(),
            before: before_val,
            after: after_val,
        }];
        let changes = vec![FileChange {
            path: file.to_owned(),
            before: (!created_concept).then_some(current.clone()),
            after: Some(text.clone()),
        }];

        self.field_provenance_problem = None;
        if created_concept {
            if !create_new_file_atomic(&path, &text)? {
                let latest_disk = self.read_settings_file(&path).unwrap_or_default();
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
        } else {
            let latest_disk = self.read_settings_file(&path)?;
            if latest_disk != current {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
            write_source(&self.root, file, &text)?;
        }
        let at = provenance_now();
        let mut records = Vec::new();
        if created_concept {
            records.extend(reset_field_records(&prov, file, &at));
        }
        records.push(Record {
            file: Some(file.to_owned()),
            key: Some(key.to_owned()),
            origin: AI.to_owned(),
            task: task.to_owned(),
            model: model.to_owned(),
            at,
            ..Record::default()
        });
        if let Err(e) = append_provenance(&self.root, &records) {
            let rb_res = if created_concept {
                safe_rollback_remove(&self.root, file, &text)
            } else {
                safe_rollback_write(&self.root, file, &text, &current)
            };
            if let Err(rb_err) = rb_res {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらにファイルの巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }
        self.settings_written.insert(file.to_owned(), text.clone());
        if !is_idea_path(file) && !is_plot_path(file) {
            self.reload_settings()?;
        }
        Ok(AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        })
    }

    /// 企画書（`concept.md`）の `endings` 配列末尾へ 1 件だけ安全追記する（W702 用。T6-06、D103）。
    /// 既存の `endings` 配列要素を 1 つも破壊せず、同一 ID の重複や外部編集競合を拒否し、Undo 情報を返す。
    pub fn append_concept_ending(
        &mut self,
        ending_id: &str,
        name: &str,
        intent: &str,
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<AdoptEdit, ProjectError> {
        let ending_id = ending_id.trim();
        let name = name.trim();
        let intent_norm = intent.replace("\r\n", "\n").replace('\r', "\n");
        let intent_trimmed = intent_norm.trim();
        if ending_id.is_empty()
            || ending_id
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(ProjectError::Refused(
                "エンディングIDの形式が正しくありません".to_owned(),
            ));
        }
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(ProjectError::Refused(
                "エンディング名が空か制御文字を含んでいます".to_owned(),
            ));
        }
        if crate::ai::has_disallowed_control(intent_trimmed, true) {
            return Err(ProjectError::Refused(
                "エンディングの狙いに使用できない制御文字が含まれています".to_owned(),
            ));
        }
        let path = self.entry_path(CONCEPT_FILE)?;
        self.ensure_inside_root(&path)?;
        let mut created_concept = false;
        let current = match self.read_settings_file(&path) {
            Ok(text) => text,
            Err(ProjectError::Io { source, .. } | ProjectError::Write { source, .. })
                if source.kind() == io::ErrorKind::NotFound && seen.is_empty() =>
            {
                created_concept = true;
                CONCEPT_TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        if !created_concept && seen.is_empty() {
            return Ok(AdoptEdit::Conflict { text: current });
        }
        if !created_concept && has_unterminated_front(&current) {
            return Ok(AdoptEdit::Unsupported {
                message: "企画書のフロントマターに閉じの `---` が無いため追記しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let cur_front = front_fields(&current).map_err(|e| {
            error(
                &path,
                io::ErrorKind::InvalidData,
                &format!("企画書のフロントマターを YAML として読めません：{e}"),
            )
        })?;
        if !created_concept && current != seen {
            let Ok(seen_front) = front_fields(seen) else {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            };
            if cur_front.get("endings") != seen_front.get("endings") {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            }
        }
        let mut merged = match cur_front.get("endings") {
            None | Some(serde_json::Value::Null) => Vec::new(),
            Some(serde_json::Value::Array(items)) => items.clone(),
            Some(_) => {
                return Ok(AdoptEdit::Unsupported {
                    message:
                        "企画書の endings が配列ではないため追記できません（ソース表示で直します）"
                            .to_owned(),
                });
            }
        };
        let already_exists = merged.iter().any(|item| match item {
            serde_json::Value::Object(map) => {
                map.get("id").and_then(serde_json::Value::as_str) == Some(ending_id)
            }
            serde_json::Value::String(s) => s.trim() == ending_id,
            _ => false,
        });
        if already_exists {
            return Err(ProjectError::Refused(format!(
                "エンディング {ending_id} はすでに企画書に登録されています"
            )));
        }
        let mut obj = serde_json::Map::new();
        obj.insert(
            "id".to_owned(),
            serde_json::Value::String(ending_id.to_owned()),
        );
        obj.insert(
            "name".to_owned(),
            serde_json::Value::String(name.to_owned()),
        );
        obj.insert(
            "intent".to_owned(),
            serde_json::Value::String(intent_trimmed.to_owned()),
        );
        merged.push(serde_json::Value::Object(obj));
        let next_val = serde_json::Value::Array(merged);
        let text = match set_field(&current, "endings", &next_val) {
            Ok(t) => t,
            Err(e) => {
                return Ok(AdoptEdit::Unsupported {
                    message: e.to_string(),
                });
            }
        };

        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため追記できません",
            ));
        }
        let prov = read_provenance(&self.root)?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に追記できません",
            ));
        }
        let latest = prov.latest_fields();
        let prior_provenance = vec![if created_concept {
            PriorFieldProvenance {
                file: CONCEPT_FILE.to_owned(),
                key: "endings".to_owned(),
                ..PriorFieldProvenance::default()
            }
        } else {
            match latest.get(&(CONCEPT_FILE, "endings")) {
                Some(rec) => PriorFieldProvenance {
                    file: CONCEPT_FILE.to_owned(),
                    key: "endings".to_owned(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                },
                None => PriorFieldProvenance {
                    file: CONCEPT_FILE.to_owned(),
                    key: "endings".to_owned(),
                    ..PriorFieldProvenance::default()
                },
            }
        }];
        let diffs = vec![crate::ai::FieldDiffItem {
            key: "endings".to_owned(),
            before: cur_front.get("endings").cloned(),
            after: Some(next_val),
        }];
        let changes = vec![FileChange {
            path: CONCEPT_FILE.to_owned(),
            before: (!created_concept).then_some(current.clone()),
            after: Some(text.clone()),
        }];

        self.field_provenance_problem = None;
        if created_concept {
            if !create_new_file_atomic(&path, &text)? {
                let latest_disk = self.read_settings_file(&path).unwrap_or_default();
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
        } else {
            let latest_disk = self.read_settings_file(&path)?;
            if latest_disk != current {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
            write_source(&self.root, CONCEPT_FILE, &text)?;
        }
        let at = provenance_now();
        let mut records = Vec::new();
        if created_concept {
            records.extend(reset_field_records(&prov, CONCEPT_FILE, &at));
        }
        records.push(Record {
            file: Some(CONCEPT_FILE.to_owned()),
            key: Some("endings".to_owned()),
            origin: AI.to_owned(),
            task: task.to_owned(),
            model: model.to_owned(),
            at,
            ..Record::default()
        });
        if let Err(e) = append_provenance(&self.root, &records) {
            let rb_res = if created_concept {
                safe_rollback_remove(&self.root, CONCEPT_FILE, &text)
            } else {
                safe_rollback_write(&self.root, CONCEPT_FILE, &text, &current)
            };
            if let Err(rb_err) = rb_res {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらに企画書の巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }
        self.settings_written
            .insert(CONCEPT_FILE.to_owned(), text.clone());
        self.reload_settings()?;
        Ok(AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        })
    }

    /// AI が提案した新規設定DBエントリを 1 件だけ安全に新規作成する（T6-05・T6-06、D103）。
    /// 既存エントリや同名ファイルが既に存在する場合は必ず拒否する（`create_new(true)` で TOCTOU 上書きも防止）。
    pub fn create_ai_entry_only(
        &mut self,
        draft: &crate::ai::EntryDraft,
        task: &str,
        model: &str,
    ) -> Result<EntryCreated, ProjectError> {
        if draft.type_id == "scene" {
            return Err(ProjectError::Refused(
                "scene は設定DBのエントリ型ではないため作成できません".to_owned(),
            ));
        }
        if !self
            .project
            .bible
            .types
            .iter()
            .any(|t| t.id == draft.type_id)
        {
            return Err(ProjectError::Refused(format!(
                "設定DBに型 {} が無いため作成できません",
                draft.type_id
            )));
        }
        if self
            .project
            .bible
            .entries
            .iter()
            .any(|e| e.type_id == draft.type_id && e.id == draft.id)
        {
            return Err(ProjectError::Refused(format!(
                "すでに {}（{}）が存在するため作成しません（既存エントリは上書きしません）",
                draft.id, draft.type_id
            )));
        }
        if let Some(name) = crate::ai::character_overlap(&self.project, draft) {
            return Err(ProjectError::Refused(format!(
                "{}「{}」は今あるキャラクターと「{name}」が重なるため作成しません",
                draft.id, draft.name
            )));
        }
        let file = self.check_new_entry(&draft.type_id, &draft.id, &draft.name, false)?;
        if !file.starts_with("bible/entries/") || !is_entry_or_concept_path(&file) {
            return Err(ProjectError::Refused(format!(
                "不正なエントリ作成先パスです：{file}"
            )));
        }
        let full = self.root.join(&file);
        self.ensure_inside_root(&full)?;
        let (text, written) =
            crate::ai::new_entry_text(&self.project, draft).map_err(ProjectError::Refused)?;

        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため作成できません",
            ));
        }
        let prov = read_provenance(&self.root)?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に作成できません",
            ));
        }
        let prior_provenance: Vec<PriorFieldProvenance> = written
            .iter()
            .map(|key| PriorFieldProvenance {
                file: file.clone(),
                key: key.clone(),
                ..PriorFieldProvenance::default()
            })
            .collect();

        let folder = self.root.join(format!("bible/entries/{}", draft.type_id));
        fs::create_dir_all(&folder).map_err(|source| ProjectError::Write {
            path: folder.clone(),
            source,
        })?;
        self.ensure_inside_root(&folder)?;
        self.ensure_inside_root(&full)?;
        // `create_new(true)` で既存ファイルへの上書きを OS レベルで拒否する。
        let mut handle = match OpenOptions::new().write(true).create_new(true).open(&full) {
            Ok(h) => h,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(ProjectError::Refused(format!(
                    "{file} はすでに存在するため作成しません（既存エントリは上書きしません）"
                )));
            }
            Err(source) => {
                return Err(ProjectError::Write {
                    path: full.clone(),
                    source,
                });
            }
        };
        if let Err(source) = handle
            .write_all(text.as_bytes())
            .and_then(|()| handle.flush())
        {
            drop(handle);
            let _ = fs::remove_file(&full);
            return Err(ProjectError::Write {
                path: full.clone(),
                source,
            });
        }
        drop(handle);

        let at = provenance_now();
        let mut records = reset_field_records(&prov, &file, &at);
        for key in &written {
            records.push(Record {
                file: Some(file.clone()),
                key: Some(key.clone()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            });
        }
        if !records.is_empty()
            && let Err(e) = append_provenance(&self.root, &records)
        {
            if let Err(rb_err) = safe_rollback_remove(&self.root, &file, &text) {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらに作成ファイルの巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }

        self.field_provenance_problem = None;
        self.settings_written.insert(file.clone(), text.clone());
        self.reload_settings()?;
        Ok(EntryCreated {
            path: file,
            text,
            written,
            prior_provenance,
        })
    }

    /// [`Workspace::create_ai_entry_only`] で新規作成した設定DBエントリを 1 手で取り消す（T6-05・T6-06、D103）。
    /// 作成後に変更されていないことをディスク一致で検証してからファイルを削除し、出自も巻き戻す。
    pub fn undo_created_entry(
        &mut self,
        path: &str,
        expected_text: &str,
        prior_provenance: &[PriorFieldProvenance],
    ) -> Result<(), ProjectError> {
        let refused = ProjectError::Refused;
        if !path.starts_with("bible/entries/") || !is_entry_or_concept_path(path) {
            return Err(refused(format!(
                "{path} は設定DBのエントリではないため作成を取り消せません"
            )));
        }
        let full = self.root.join(path);
        self.ensure_inside_root(&full)?;
        match read_disk(&full) {
            Disk::Text(on_disk) if on_disk == expected_text => {}
            Disk::Missing => {
                return Err(refused(format!("{path} はすでに無いため取り消せません")));
            }
            Disk::Unreadable => {
                return Err(refused(format!("{path} を読めないため取り消せません")));
            }
            Disk::Text(_) => {
                return Err(refused(format!(
                    "{path} は作成した後に編集されているため取り消せません"
                )));
            }
        }
        if fs::metadata(&full).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &full,
                io::ErrorKind::PermissionDenied,
                "読み取り専用のファイルのため取り消せません",
            ));
        }

        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため取り消せません",
            ));
        }

        let at = provenance_now();
        let mut records = Vec::new();
        let mut covered = BTreeSet::new();
        for prior in prior_provenance {
            if prior.file != path {
                return Err(refused(format!(
                    "取り消し対象外のファイル {} の出自は復元できません",
                    prior.file
                )));
            }
            if prior.key.is_empty() || prior.key.chars().any(char::is_control) {
                return Err(refused("出自の項目名が不正です".to_owned()));
            }
            if let Some(origin) = prior.origin.as_deref()
                && !matches!(origin, HUMAN | AI | AI_EDITED)
            {
                return Err(refused(format!("知らない出自「{origin}」は復元できません")));
            }
            if !covered.insert(prior.key.as_str()) {
                continue;
            }
            let (origin, task, model) = match prior.origin.as_deref() {
                None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new()),
                Some(AI) => (AI.to_owned(), prior.task.clone(), prior.model.clone()),
                Some(AI_EDITED) => (
                    AI_EDITED.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                ),
                Some(_) => unreachable!(),
            };
            records.push(Record {
                file: Some(prior.file.clone()),
                key: Some(prior.key.clone()),
                origin,
                task,
                model,
                at: at.clone(),
                ..Record::default()
            });
        }

        fs::remove_file(&full).map_err(|source| ProjectError::Write {
            path: full.clone(),
            source,
        })?;
        if !records.is_empty()
            && let Err(e) = append_provenance(&self.root, &records)
        {
            if let Err(rb_err) = write_source(&self.root, path, expected_text) {
                return Err(refused(format!(
                    "出自の復元に失敗しました（{e}）。さらに削除の巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            let _ = self.reload_settings();
            return Err(e);
        }
        self.settings_written.remove(path);
        self.reload_settings()?;
        Ok(())
    }

    /// AI の下書きの項目の案を採用する（人の操作。T4-4）：企画書かエントリの、その項目の値を案で置き換え（本文は
    /// [`crate::provenance::BODY_KEY`]）、出自を `ai` と記録する。`seen` は画面が案を見せたときの内容で、外部でその
    /// 項目が変わっていれば書かずに [`EntryEdit::Conflict`] を返す。出自を書けなければ
    /// [`Self::take_field_provenance_problem`] で受け取れる。
    pub fn adopt_field_proposal(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<EntryEdit, ProjectError> {
        if !is_field_file(file) {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        let mut created_concept = false;
        let current = match self.read_settings_file(&path) {
            Ok(text) => text,
            Err(ProjectError::Io { source, .. } | ProjectError::Write { source, .. })
                if file == CONCEPT_FILE
                    && source.kind() == io::ErrorKind::NotFound
                    && seen.is_empty() =>
            {
                created_concept = true;
                crate::scaffold::CONCEPT_TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        let body = key == crate::provenance::BODY_KEY;
        if !created_concept && current != seen {
            let changed = if body {
                body_of(&current) != body_of(seen)
            } else {
                let at = |text: &str| front_fields(text).ok().and_then(|f| f.get(key).cloned());
                at(&current) != at(seen)
            };
            if changed {
                return Ok(EntryEdit::Conflict { text: current });
            }
        }
        let text = if body {
            let Some(body) = value.as_str() else {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "本文の案が文字列ではありません",
                ));
            };
            set_body(&current, body)
        } else {
            match set_field(&current, key, value) {
                Ok(text) => text,
                Err(e) => {
                    return Ok(EntryEdit::Unsupported {
                        message: e.to_string(),
                    });
                }
            }
        };
        self.write_settings_file(file, &text)?;
        if created_concept {
            self.reset_stale_fields(CONCEPT_FILE);
        }
        self.field_provenance_problem = self
            .record_ai_fields(file, &[key.to_owned()], task, model)
            .err();
        Ok(EntryEdit::Saved { text })
    }

    /// AI の項目案を1件または複数件まとめて採用する（T4-39、D095）。
    ///
    /// すべての対象項目について型・モード・別名衝突・`seen` との衝突・フロントマター整合を先に確認し、
    /// 1つでも衝突・失敗すればファイルを書き換えずに返す（原子的な一括採用）。値が変わった項目だけ
    /// 出自を `ai` と記録する。
    pub fn adopt_field_proposals(
        &mut self,
        file: &str,
        items: &[FieldAdoptItem],
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<AdoptEdit, ProjectError> {
        if !is_field_file(file) {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        if items.is_empty() {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "採用する項目がありません",
            ));
        }
        let mut seen_keys = BTreeSet::new();
        for item in items {
            let k = item.key.as_str();
            if k.is_empty()
                || k != k.trim()
                || k.chars().any(char::is_control)
                || matches!(k, "id" | "name" | "status")
            {
                return Err(error(
                    &self.root.join(file),
                    io::ErrorKind::InvalidInput,
                    &format!("項目 {k:?} は採用で書き換えられません"),
                ));
            }
            if !seen_keys.insert(k) {
                return Err(error(
                    &self.root.join(file),
                    io::ErrorKind::InvalidInput,
                    &format!("項目 {k} が重複しています"),
                ));
            }
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let current = self.read_settings_file(&path)?;

        // 未終端の `---` フロントマターを持つファイルに本文置換等を適用するとフロントマターごと消えるため拒否する。
        if has_unterminated_front(&current) {
            return Ok(AdoptEdit::Unsupported {
                message: "フロントマターに閉じの `---` が無いため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }

        let orig_has_front = has_front(&current);
        let orig_front = front_fields(&current);
        if current != seen {
            if has_unterminated_front(seen) {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            }
            let seen_has_front = has_front(seen);
            let seen_front = front_fields(seen);
            let (Ok(cur_map), Ok(seen_map)) = (&orig_front, &seen_front) else {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            };
            if orig_has_front != seen_has_front
                || cur_map.get("id") != seen_map.get("id")
                || cur_map.get("name") != seen_map.get("name")
            {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            }
            for item in items {
                let changed = if item.key == crate::provenance::BODY_KEY {
                    body_of(&current).replace("\r\n", "\n") != body_of(seen).replace("\r\n", "\n")
                } else {
                    cur_map.get(&item.key) != seen_map.get(&item.key)
                };
                if changed {
                    let _ = self.reload_settings();
                    return Ok(AdoptEdit::Conflict { text: current });
                }
            }
        }

        // 設定DBのエントリなら現在の型定義を突き合わせて、削除済み項目や型不一致の書き込みを防ぐ。
        let bible_entry = if file.starts_with("bible/entries/") {
            let Some(e) = self.project.bible.entries.iter().find(|e| e.path == file) else {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "設定DBのエントリが見つかりません",
                ));
            };
            Some((e.id.clone(), e.type_id.clone()))
        } else {
            None
        };
        let type_fields = bible_entry.as_ref().and_then(|(_, type_id)| {
            self.project
                .bible
                .types
                .iter()
                .find(|t| &t.id == type_id)
                .map(|t| t.fields.clone())
        });
        let other_characters: Vec<_> = match &bible_entry {
            Some((id, type_id)) if type_id == self.project.bible.character_type() => self
                .project
                .characters
                .iter()
                .filter(|c| &c.id != id)
                .cloned()
                .collect(),
            _ => Vec::new(),
        };

        let mut text = current.clone();
        let mut written_keys = Vec::with_capacity(items.len());
        for item in items {
            if item.key == crate::provenance::BODY_KEY {
                let Some(prop) = item.value.as_str() else {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidInput,
                        "本文の案が文字列ではありません",
                    ));
                };
                let cur_norm = body_of(&text).replace("\r\n", "\n");
                let prop_norm = prop.replace("\r\n", "\n");
                let next_body = match item.mode {
                    FieldAdoptMode::Replace => {
                        if prop_norm.trim().is_empty() {
                            String::new()
                        } else if prop_norm.ends_with('\n') {
                            prop_norm
                        } else {
                            format!("{prop_norm}\n")
                        }
                    }
                    FieldAdoptMode::Append => {
                        let prop_body = prop_norm.trim_matches(['\r', '\n']);
                        if cur_norm.trim().is_empty() {
                            if prop_body.is_empty() {
                                cur_norm.clone()
                            } else {
                                format!("{prop_body}\n")
                            }
                        } else if prop_body.is_empty() {
                            cur_norm.clone()
                        } else {
                            format!("{}\n\n{prop_body}\n", cur_norm.trim_end_matches('\n'))
                        }
                    }
                    FieldAdoptMode::AddUnique => {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            "本文にリスト追加は使えません",
                        ));
                    }
                };
                if next_body.trim() == cur_norm.trim() {
                    continue;
                }
                text = set_body(&text, &next_body);
                written_keys.push(item.key.clone());
                continue;
            }

            let field_def = if let Some(ref defs) = type_fields {
                let Some(def) = defs.iter().find(|f| f.key == item.key) else {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidInput,
                        &format!("項目 {} は現在の型定義にありません", item.key),
                    ));
                };
                Some(def)
            } else {
                None
            };
            if let Some(def) = field_def {
                match item.mode {
                    FieldAdoptMode::Append if def.kind != FieldType::Longtext => {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("項目 {} は複数行ではないため追記できません", item.key),
                        ));
                    }
                    FieldAdoptMode::AddUnique
                        if !matches!(def.kind, FieldType::List { .. } | FieldType::Multiselect) =>
                    {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("項目 {} はリストではないため追加できません", item.key),
                        ));
                    }
                    _ => {}
                }
            }

            let cur_val = front_fields(&text)
                .ok()
                .and_then(|f| f.get(&item.key).cloned());
            let final_val = match item.mode {
                FieldAdoptMode::Replace => item.value.clone(),
                FieldAdoptMode::Append => {
                    let Some(prop) = item.value.as_str() else {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("{} の追記の案が文字列ではありません", item.key),
                        ));
                    };
                    let prop_norm = prop.replace("\r\n", "\n");
                    let prop_body = prop_norm.trim_matches(['\r', '\n']);
                    match &cur_val {
                        None | Some(serde_json::Value::Null) => {
                            serde_json::Value::String(prop_body.to_owned())
                        }
                        Some(serde_json::Value::String(cur)) => {
                            let cur_norm = cur.replace("\r\n", "\n");
                            if cur_norm.trim().is_empty() {
                                serde_json::Value::String(prop_body.to_owned())
                            } else if prop_body.is_empty() {
                                serde_json::Value::String(cur_norm)
                            } else {
                                serde_json::Value::String(format!(
                                    "{}\n{prop_body}",
                                    cur_norm.trim_end_matches('\n')
                                ))
                            }
                        }
                        Some(_) => {
                            return Err(error(
                                &path,
                                io::ErrorKind::InvalidInput,
                                &format!("{} は文字列ではないため追記できません", item.key),
                            ));
                        }
                    }
                }
                FieldAdoptMode::AddUnique => {
                    let Some(prop_arr) = item.value.as_array() else {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("{} のリスト追加の案がリストではありません", item.key),
                        ));
                    };
                    let mut merged: Vec<serde_json::Value> = match &cur_val {
                        None | Some(serde_json::Value::Null) => Vec::new(),
                        Some(serde_json::Value::Array(existing)) => existing.clone(),
                        Some(serde_json::Value::String(s)) if s.trim().is_empty() => Vec::new(),
                        Some(serde_json::Value::Object(_)) => {
                            return Err(error(
                                &path,
                                io::ErrorKind::InvalidInput,
                                &format!("{} は対応表のためリスト追加できません", item.key),
                            ));
                        }
                        Some(scalar) => vec![scalar.clone()],
                    };
                    for v in prop_arr {
                        if !merged.contains(v) {
                            merged.push(v.clone());
                        }
                    }
                    serde_json::Value::Array(merged)
                }
            };

            // 型定義に照らして最終値を検証する（伏線の payoff リスト特例を含む）。
            if let (Some((_, type_id)), Some(def)) = (&bible_entry, field_def) {
                let payoff = type_id == FORESHADOW_TYPE && def.key == FORESHADOW_PAYOFF;
                if !payoff && let Some(problem) = check_value(&def.kind, &def.options, &final_val) {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidInput,
                        &format!("{} は{problem}", item.key),
                    ));
                }
            }
            // キャラクターの呼び名が他キャラのID・名前・呼び名と重なると話者解決が壊れるため防ぐ。
            if item.key == "aliases"
                && !other_characters.is_empty()
                && let Some(arr) = final_val.as_array()
            {
                for alias in arr.iter().filter_map(serde_json::Value::as_str) {
                    let trimmed = alias.trim();
                    if !trimmed.is_empty()
                        && !matches!(
                            resolve_character_in(&other_characters, trimmed),
                            Resolution::NotFound
                        )
                    {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!(
                                "呼び名「{trimmed}」はほかのキャラクターの名前・呼び名と重なるため採用できません"
                            ),
                        ));
                    }
                }
            }

            // 値が実質変わっていなければ書き込み・出自記録ともスキップする（人手入力への誤った AI 出自付与を防ぐ）。
            let unchanged = match (&cur_val, &final_val) {
                (Some(serde_json::Value::String(a)), serde_json::Value::String(b)) => {
                    a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
                }
                (Some(a), b) => a == b,
                (None, _) => false,
            };
            if unchanged {
                continue;
            }
            match set_field(&text, &item.key, &final_val) {
                Ok(next) => {
                    text = next;
                    written_keys.push(item.key.clone());
                }
                Err(e) => {
                    return Ok(AdoptEdit::Unsupported {
                        message: e.to_string(),
                    });
                }
            }
        }

        if written_keys.is_empty() {
            return Ok(AdoptEdit::Saved {
                text: current,
                changes: Vec::new(),
                diffs: Vec::new(),
                prior_provenance: Vec::new(),
            });
        }

        // 本文経由の偽フロントマター注入や未終端 `---` 破損が無いことを書く前に検証する。
        if has_unterminated_front(&text) {
            return Ok(AdoptEdit::Unsupported {
                message: "書き換え後に未終端のフロントマターになるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let after_has_front = has_front(&text);
        let Ok(after_front) = front_fields(&text) else {
            return Ok(AdoptEdit::Unsupported {
                message: "書き換え後のフロントマターを読めないため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        };
        if let Ok(before_front) = &orig_front
            && (after_has_front != orig_has_front
                || after_front.get("id") != before_front.get("id")
                || after_front.get("name") != before_front.get("name")
                || after_front.get("status") != before_front.get("status"))
        {
            return Ok(AdoptEdit::Unsupported {
                message: "書き換えでフロントマターの構造や識別子が変わるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }

        // 出自の読込と差分計算は、最終ディスク一致検証の「前」に済ませて TOCTOU ウィンドウを最小化する。
        // 出自記録が読めない・壊れているときは元の出自を human と偽造せず採用を中止する（fail-closed）。
        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        let prov = read_provenance(&self.root)?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に一括採用できません",
            ));
        }
        let latest = prov.latest_fields();
        let prior_provenance: Vec<PriorFieldProvenance> = written_keys
            .iter()
            .map(|key| match latest.get(&(file, key.as_str())) {
                Some(rec) => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.clone(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                },
                None => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.clone(),
                    ..PriorFieldProvenance::default()
                },
            })
            .collect();

        // 変更前→変更後の項目差分を組み立てる（第3段の影響範囲スキャンへ渡せる形。T4-41）。
        let diffs: Vec<crate::ai::FieldDiffItem> =
            if let Ok(d) = crate::ai::diff_entry_texts(&self.project, file, &current, &text) {
                d
            } else {
                written_keys
                    .iter()
                    .map(|key| {
                        let (before, after) = if key == crate::provenance::BODY_KEY {
                            let b = body_of(&current).replace("\r\n", "\n");
                            let a = body_of(&text).replace("\r\n", "\n");
                            (
                                (!b.trim().is_empty())
                                    .then(|| serde_json::Value::String(b.trim().to_owned())),
                                (!a.trim().is_empty())
                                    .then(|| serde_json::Value::String(a.trim().to_owned())),
                            )
                        } else {
                            (
                                orig_front.as_ref().ok().and_then(|m| m.get(key).cloned()),
                                after_front.get(key).cloned(),
                            )
                        };
                        crate::ai::FieldDiffItem {
                            key: key.clone(),
                            before,
                            after,
                        }
                    })
                    .collect()
            };

        let changes = vec![FileChange {
            path: file.to_owned(),
            before: Some(current.clone()),
            after: Some(text.clone()),
        }];

        // 書き込み直前にシンボリックリンクと外部変更・出自記録の書込権限を最終確認する。
        self.ensure_inside_root(&path)?;
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため採用できません",
            ));
        }
        let latest_disk = self.read_settings_file(&path)?;
        if latest_disk != current {
            let _ = self.reload_settings();
            return Ok(AdoptEdit::Conflict { text: latest_disk });
        }

        self.field_provenance_problem = None;
        write_source(&self.root, file, &text)?;
        let at = provenance_now();
        let prov_records: Vec<Record> = written_keys
            .iter()
            .map(|key| Record {
                file: Some(file.to_owned()),
                key: Some(key.clone()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            })
            .collect();
        if !prov_records.is_empty()
            && let Err(e) = append_provenance(&self.root, &prov_records)
        {
            if let Err(rb_err) = safe_rollback_write(&self.root, file, &text, &current) {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらにファイルの巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }
        self.settings_written.insert(file.to_owned(), text.clone());
        if !is_idea_path(file) && !is_plot_path(file) {
            self.reload_settings()?;
        }
        Ok(AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        })
    }

    /// 設定DBエントリ・企画書の現在内容をアイデアメモ（`ideas/idea-NNN.md`、`status: 保留`、人手出自）へ
    /// 可読かつ無損失に退避する（大幅見直し前のスナップショット。T4-40、D096）。
    pub fn snapshot_entry(
        &mut self,
        file: &str,
        reason: Option<&str>,
    ) -> Result<(String, String), ProjectError> {
        if !is_entry_or_concept_path(file) {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let raw = self.read_settings_file(&path)?;

        // 要約と全文退避でリビジョンが食い違わないよう、いま読んだディスク本文（`raw`）から要約を作る。
        let parsed_front = (!has_unterminated_front(&raw))
            .then(|| front_fields(&raw).ok())
            .flatten();
        let raw_body = body_of(&raw).trim();
        let (display_name, mut summary_lines) = if file == CONCEPT_FILE {
            ("企画書".to_owned(), Vec::new())
        } else {
            let entry_meta = self.project.bible.entries.iter().find(|e| e.path == file);
            let type_id_owned = entry_meta
                .map(|e| e.type_id.clone())
                .or_else(|| file.split('/').nth(2).map(str::to_owned));
            let fallback_id = entry_meta.map(|e| e.id.clone()).unwrap_or_else(|| {
                Path::new(file)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.to_owned())
            });
            let name = parsed_front
                .as_ref()
                .and_then(|m| m.get("name"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(fallback_id);
            let mut lines = Vec::new();
            if let Some(ref map) = parsed_front {
                let defs = type_id_owned
                    .as_deref()
                    .and_then(|tid| self.project.bible.types.iter().find(|t| t.id == tid))
                    .map(|t| t.fields.as_slice())
                    .unwrap_or_default();
                let mut seen_keys = BTreeSet::new();
                for def in defs {
                    if matches!(def.key.as_str(), "id" | "name" | "status") {
                        continue;
                    }
                    seen_keys.insert(def.key.as_str());
                    if let Some(val) = map.get(&def.key)
                        && let Some(rendered) = snapshot_plain_value(val)
                    {
                        lines.push(format!("- {}：{rendered}", def.label));
                    }
                }
                for (k, val) in map {
                    if !matches!(k.as_str(), "id" | "name" | "status")
                        && !seen_keys.contains(k.as_str())
                        && let Some(rendered) = snapshot_plain_value(val)
                    {
                        lines.push(format!("- {k}：{rendered}"));
                    }
                }
            }
            if !raw_body.is_empty() {
                lines.push(format!("- 本文：{raw_body}"));
            }
            (name, lines)
        };

        let mut body_parts = vec![format!("【設定スナップショット】{display_name}（{file}）")];
        if let Some(reason) = reason.map(str::trim).filter(|s| !s.is_empty()) {
            body_parts.push(format!("見直し前の退避：{reason}"));
        }
        if !summary_lines.is_empty() {
            let mut section = vec!["### 退避時点の主な設定".to_owned()];
            section.append(&mut summary_lines);
            body_parts.push(section.join("\n"));
        }
        let fence = safe_markdown_fence(&raw);
        let raw_block = if raw.ends_with('\n') {
            format!("### 元のファイル全文\n{fence}markdown\n{raw}{fence}")
        } else {
            format!("### 元のファイル全文（末尾改行なし）\n{fence}markdown\n{raw}\n{fence}")
        };
        body_parts.push(raw_block);
        let body = body_parts.join("\n\n");
        let tags = vec!["設定スナップショット".to_owned(), display_name];
        let created = provenance_now();
        self.create_idea_with_created(&body, &tags, "保留", Some(&created))
    }

    /// 設定DBエントリ・企画書への一括採用（`FileChange` ベース）を原子的に取り消し、
    /// `ai/provenance.jsonl` の項目出自も変更前の状態へ追記式で巻き戻す（T4-40、D096）。
    /// 途中のファイル書込または出自追記に失敗した場合は、書き終えたファイルを `after` へロールバックしてエラーを返す。
    pub fn restore_entry_files(
        &mut self,
        changes: &[FileChange],
        prior_provenance: &[PriorFieldProvenance],
    ) -> Result<(), ProjectError> {
        let refused = ProjectError::Refused;
        if changes.is_empty() {
            return Err(refused("取り消す変更がありません".to_owned()));
        }
        let mut seen_paths = BTreeSet::new();
        let mut changed_keys: BTreeSet<(&str, String)> = BTreeSet::new();

        // 1. 全件のパス・YAML 整合・シンボリックリンク・現在内容・書込権限を先に検証する。
        for change in changes {
            let path_str = change.path.as_str();
            if !is_entry_or_concept_path(path_str) {
                return Err(refused(format!(
                    "{path_str} は設定DBエントリでも企画書でもないので、戻せません"
                )));
            }
            if !seen_paths.insert(path_str) {
                return Err(refused(format!(
                    "{path_str} が取り消し対象に重複しています"
                )));
            }
            let Some(after) = &change.after else {
                return Err(refused(format!(
                    "{path_str} の変更後の内容が無いため戻せません"
                )));
            };
            if let Some(before) = &change.before {
                if has_unterminated_front(before) {
                    return Err(refused(format!(
                        "{path_str} の戻し先に未終端のフロントマターがあるため戻せません"
                    )));
                }
                let before_map = front_fields(before).map_err(|e| {
                    refused(format!(
                        "{path_str} の戻し先のフロントマターを YAML として読めないため戻せません：{e}"
                    ))
                })?;
                let after_map = front_fields(after).unwrap_or_default();
                for key in before_map.keys().chain(after_map.keys()) {
                    if before_map.get(key) != after_map.get(key) {
                        changed_keys.insert((path_str, key.clone()));
                    }
                }
                let b_body = body_of(before).replace("\r\n", "\n");
                let a_body = body_of(after).replace("\r\n", "\n");
                if b_body.trim() != a_body.trim() {
                    changed_keys.insert((path_str, crate::provenance::BODY_KEY.to_owned()));
                }
            } else if path_str == CONCEPT_FILE {
                // 新規作成した企画書（`concept.md`）の Undo 時は全項目（空本文含む）を変更対象として削除を許可する（T6-06）。
                let after_map = front_fields(after).unwrap_or_default();
                for key in after_map.keys() {
                    changed_keys.insert((path_str, key.clone()));
                }
                changed_keys.insert((path_str, crate::provenance::BODY_KEY.to_owned()));
            } else {
                return Err(refused(format!(
                    "{path_str} は設定ファイルなので、作ったり消したりして戻せません"
                )));
            }

            let full = self.root.join(path_str);
            self.ensure_inside_root(&full)?;
            match read_disk(&full) {
                Disk::Text(on_disk) if on_disk == *after => {}
                Disk::Unreadable => {
                    return Err(refused(format!("{path_str} を読めないので、戻せません")));
                }
                _ => {
                    return Err(refused(format!(
                        "{path_str} が書いた後に変わっているので、戻せません"
                    )));
                }
            }
            if fs::metadata(&full).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &full,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルのため戻せません",
                ));
            }
        }

        let prov_path = self.root.join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため戻せません",
            ));
        }

        // 2. 出自復元レコードを検証・事前構築する（未変更キーへの出自偽造や不正な出自値を拒否する）。
        let at = provenance_now();
        let mut records = Vec::new();
        let mut covered: BTreeSet<(&str, &str)> = BTreeSet::new();
        for prior in prior_provenance {
            if !seen_paths.contains(prior.file.as_str()) {
                return Err(refused(format!(
                    "取り消し対象外のファイル {} の出自は復元できません",
                    prior.file
                )));
            }
            if prior.key.is_empty() || prior.key.chars().any(char::is_control) {
                return Err(refused("出自の項目名が不正です".to_owned()));
            }
            if let Some(origin) = prior.origin.as_deref()
                && !matches!(origin, HUMAN | AI | AI_EDITED)
            {
                return Err(refused(format!("知らない出自「{origin}」は復元できません")));
            }
            if !changed_keys.contains(&(prior.file.as_str(), prior.key.clone())) {
                return Err(refused(format!(
                    "{} の項目 {} は変更されていないため出自を復元できません",
                    prior.file, prior.key
                )));
            }
            if !covered.insert((prior.file.as_str(), prior.key.as_str())) {
                continue;
            }
            let (origin, task, model) = match prior.origin.as_deref() {
                None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new()),
                Some(AI) => (AI.to_owned(), prior.task.clone(), prior.model.clone()),
                Some(AI_EDITED) => (
                    AI_EDITED.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                ),
                Some(_) => unreachable!(),
            };
            records.push(Record {
                file: Some(prior.file.clone()),
                key: Some(prior.key.clone()),
                origin,
                task,
                model,
                at: at.clone(),
                ..Record::default()
            });
        }
        if let Ok(prov) = read_provenance(&self.root) {
            for change in changes {
                if let (Some(after), Some(before)) = (&change.after, &change.before) {
                    for rec in edited_ai_fields(&change.path, after, before, &prov, &at) {
                        if let Some(key) = rec.key.as_deref()
                            && !covered.contains(&(change.path.as_str(), key))
                        {
                            records.push(rec);
                        }
                    }
                }
            }
        }

        // 3. 逆順にファイルを復元し、途中で失敗したら既に書き換えたファイルを `after` へロールバックする。
        let mut committed: Vec<(&str, Option<&str>, &str)> = Vec::new();
        let rollback_committed =
            |root: &Path, written: &[(&str, Option<&str>, &str)]| -> Vec<String> {
                let mut failed = Vec::new();
                for (p, _, after_text) in written.iter().rev() {
                    if let Err(e) = write_source(root, p, after_text) {
                        failed.push(format!("{p}: {e}"));
                    }
                }
                failed
            };

        for change in changes.iter().rev() {
            let path_str = change.path.as_str();
            let Some(after) = change.after.as_deref() else {
                continue;
            };
            let full = self.root.join(path_str);
            let step_err = self
                .ensure_inside_root(&full)
                .and_then(|()| match read_disk(&full) {
                    Disk::Text(on_disk) if on_disk == after => Ok(()),
                    _ => Err(refused(format!(
                        "{path_str} が戻す直前に変わったため取り消しませんでした"
                    ))),
                })
                .and_then(|()| match change.before.as_deref() {
                    Some(before) => write_source(&self.root, path_str, before),
                    None => fs::remove_file(&full).map_err(|source| ProjectError::Write {
                        path: full.clone(),
                        source,
                    }),
                });
            if let Err(err) = step_err {
                let rb_errs = rollback_committed(&self.root, &committed);
                if rb_errs.is_empty() {
                    return Err(err);
                }
                return Err(refused(format!(
                    "{err}（さらに巻き戻しにも失敗しました：{}）",
                    rb_errs.join("、")
                )));
            }
            committed.push((path_str, change.before.as_deref(), after));
        }

        // 4. 出自を追記する。失敗したら全ファイルを `after` へロールバックしてエラーを返し、
        //    出自不整合のまま成功扱いにしない（T4-40）。
        self.field_provenance_problem = None;
        if !records.is_empty()
            && let Err(err) = append_provenance(&self.root, &records)
        {
            let rb_errs = rollback_committed(&self.root, &committed);
            let _ = self.reload_settings();
            if rb_errs.is_empty() {
                return Err(err);
            }
            return Err(refused(format!(
                "出自の復元に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{}",
                rb_errs.join("、")
            )));
        }

        for (path_str, before, _) in &committed {
            match before {
                Some(b) => {
                    self.settings_written
                        .insert((*path_str).to_owned(), (*b).to_owned());
                }
                None => {
                    self.settings_written.remove(*path_str);
                }
            }
        }
        self.reload_settings()?;
        Ok(())
    }

    /// AI が書いた項目の出自を記録する（T4-4）。
    fn record_ai_fields(
        &self,
        file: &str,
        keys: &[String],
        task: &str,
        model: &str,
    ) -> Result<(), String> {
        let at = provenance_now();
        let records: Vec<Record> = keys
            .iter()
            .map(|key| Record {
                file: Some(file.to_owned()),
                key: Some(key.clone()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            })
            .collect();
        append_provenance(&self.root, &records).map_err(|e| e.to_string())
    }

    /// 企画書かエントリを作り直したパスに残っている AI の項目の記録を打ち消す（T4-3）。
    fn reset_stale_fields(&mut self, file: &str) {
        let result = read_provenance(&self.root).and_then(|provenance| {
            append_provenance(
                &self.root,
                &reset_field_records(&provenance, file, &provenance_now()),
            )
        });
        self.field_provenance_problem = result.err().map(|e| e.to_string());
    }

    /// 直前の書き換えで、企画書・エントリの項目の出自を書けなかった理由（T4-3）。
    pub fn take_field_provenance_problem(&mut self) -> Option<String> {
        self.field_provenance_problem.take()
    }

    /// 設定DBのエントリのファイル（読めたかどうかによらず、`bible/entries/<型>/*.md` のすべて）。
    /// パスの順。作品フォルダ外を指すシンボリックリンクは読み飛ばし、内容がUTF-8で読めなければ `None`。
    pub fn entry_files(&self) -> Vec<(String, Option<String>)> {
        let mut files = Vec::new();
        let entries_root = self.root.join("bible/entries");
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
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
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
                io::ErrorKind::InvalidInput,
                "通常ファイルではないため読めません",
            ));
        }
        self.read_settings_file(&path)
    }

    /// 履歴・退避スナップショットから選んだ複数項目を一括復元する（T5-11、D099）。
    /// `seen` で fail-closed に衝突検知し、重複ターゲット・`id` 改変・型不一致・フロントマター破損を拒否したうえで
    /// 1 回の書込で反映し（再読込失敗時は自動ロールバック）、人手編集として出自を更新する。
    pub fn restore_entry_fields_from_history(
        &mut self,
        file: &str,
        items: &[crate::history::FieldRestoreItem],
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        if !is_entry_or_concept_path(file) {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        if items.is_empty() {
            return Ok(EntryEdit::Unsupported {
                message: "復元する項目が選ばれていません".to_owned(),
            });
        }
        let mut target_seen: BTreeSet<(bool, &str)> = BTreeSet::new();
        for item in items {
            if !target_seen.insert((item.is_body, item.key.as_str())) {
                return Ok(EntryEdit::Unsupported {
                    message: format!("復元対象の項目 {} が重複しています", item.key),
                });
            }
            if item.is_body {
                if !item.present || !item.value.is_string() {
                    return Ok(EntryEdit::Unsupported {
                        message: "本文の復元値が文字列ではありません".to_owned(),
                    });
                }
            } else {
                let k = item.key.as_str();
                if k == "id" {
                    return Ok(EntryEdit::Unsupported {
                        message:
                            "id は部分復元できません（ID の変更は「IDを変える」を使ってください）"
                                .to_owned(),
                    });
                }
                if k.is_empty() || k != k.trim() || k.chars().any(char::is_control) {
                    return Ok(EntryEdit::Unsupported {
                        message: format!("項目名 {k:?} は復元できません"),
                    });
                }
            }
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let current = self.read_settings_file(&path)?;
        if has_unterminated_front(&current) {
            return Ok(EntryEdit::Unsupported {
                message: "フロントマター（---）が閉じていないため復元できません".to_owned(),
            });
        }
        let orig_has_front = has_front(&current);
        let orig_front = front_fields(&current);
        // fail-closed な衝突検知：構文破損・フロントマター構造変化・id 変化・対象項目の変化があれば拒否する。
        if current != seen {
            if has_unterminated_front(seen) {
                let _ = self.reload_settings();
                return Ok(EntryEdit::Conflict { text: current });
            }
            let seen_has_front = has_front(seen);
            let seen_front = front_fields(seen);
            let (Ok(cur_map), Ok(seen_map)) = (&orig_front, &seen_front) else {
                let _ = self.reload_settings();
                return Ok(EntryEdit::Conflict { text: current });
            };
            if orig_has_front != seen_has_front || cur_map.get("id") != seen_map.get("id") {
                let _ = self.reload_settings();
                return Ok(EntryEdit::Conflict { text: current });
            }
            for item in items {
                let changed = if item.is_body {
                    body_of(seen).replace("\r\n", "\n") != body_of(&current).replace("\r\n", "\n")
                } else {
                    seen_map.contains_key(&item.key) != cur_map.contains_key(&item.key)
                        || seen_map.get(&item.key) != cur_map.get(&item.key)
                };
                if changed {
                    let _ = self.reload_settings();
                    return Ok(EntryEdit::Conflict { text: current });
                }
            }
        }

        // 型定義または企画書の既知スキーマに対して復元値の妥当性を事前検証する。
        let type_id = (file != CONCEPT_FILE).then(|| {
            self.project
                .bible
                .entries
                .iter()
                .find(|e| e.path == file)
                .map(|e| e.type_id.clone())
                .or_else(|| file.split('/').nth(2).map(str::to_owned))
        });
        let type_id = type_id.flatten();
        let type_fields = type_id.as_deref().and_then(|tid| {
            self.project
                .bible
                .types
                .iter()
                .find(|t| t.id == tid)
                .map(|t| t.fields.clone())
        });

        for item in items {
            if item.is_body || !item.present {
                continue;
            }
            if file == CONCEPT_FILE {
                let valid = match item.key.as_str() {
                    "logline" | "theme" | "tone" => item.value.is_null() || item.value.is_string(),
                    "volume" => item.value.is_null() || item.value.is_object(),
                    "main_characters" | "endings" => item.value.is_null() || item.value.is_array(),
                    _ => true,
                };
                if !valid {
                    return Ok(EntryEdit::Unsupported {
                        message: format!(
                            "企画書の項目 {} の型が一致しないため復元できません",
                            item.key
                        ),
                    });
                }
            } else {
                if item.key == "name" {
                    let ok = item
                        .value
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty() && !s.contains(['\r', '\n']));
                    if !ok {
                        return Ok(EntryEdit::Unsupported {
                            message: "name は空でない1行の文字列である必要があります".to_owned(),
                        });
                    }
                }
                if let (Some(tid), Some(defs)) = (type_id.as_deref(), type_fields.as_ref())
                    && let Some(def) = defs.iter().find(|f| f.key == item.key)
                {
                    let payoff = tid == FORESHADOW_TYPE && def.key == FORESHADOW_PAYOFF;
                    if !payoff
                        && let Some(problem) = check_value(&def.kind, &def.options, &item.value)
                    {
                        return Ok(EntryEdit::Unsupported {
                            message: format!("{} は{problem}", item.key),
                        });
                    }
                }
            }
        }

        let mut next = current.clone();
        for item in items {
            if item.is_body {
                let Some(body) = item.value.as_str() else {
                    return Ok(EntryEdit::Unsupported {
                        message: "本文の復元値が文字列ではありません".to_owned(),
                    });
                };
                next = set_body(&next, body);
            } else if !item.present {
                match remove_field(&next, &item.key) {
                    Ok(updated) => next = updated,
                    Err(e) => {
                        return Ok(EntryEdit::Unsupported {
                            message: e.to_string(),
                        });
                    }
                }
            } else {
                match set_field(&next, &item.key, &item.value) {
                    Ok(updated) => next = updated,
                    Err(e) => {
                        return Ok(EntryEdit::Unsupported {
                            message: e.to_string(),
                        });
                    }
                }
            }
        }

        // 書込前にフロントマター整合性・id 不変性を検証する（本文による偽フロントマター注入等を遮断）。
        if has_unterminated_front(&next) {
            return Ok(EntryEdit::Unsupported {
                message: "復元後に未終端のフロントマターになるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let after_has_front = has_front(&next);
        let Ok(after_front) = front_fields(&next) else {
            return Ok(EntryEdit::Unsupported {
                message:
                    "復元後のフロントマターを読めないため反映しませんでした（ソース表示で直します）"
                        .to_owned(),
            });
        };
        let touched_front = items.iter().any(|i| !i.is_body);
        if let Ok(before_front) = &orig_front
            && ((!touched_front && after_has_front != orig_has_front)
                || (orig_has_front && !after_has_front)
                || after_front.get("id") != before_front.get("id"))
        {
            return Ok(EntryEdit::Unsupported {
                message: "復元でフロントマターの構造や id が変わるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }

        if next != current {
            self.ensure_inside_root(&path)?;
            write_source(&self.root, file, &next)?;
            if let Err(err) = self.reload_settings() {
                let _ = write_source(&self.root, file, &current);
                let _ = self.reload_settings();
                return Err(err);
            }
            self.settings_written.insert(file.to_owned(), next.clone());
            self.record_edited_ai_fields(file, &current, &next);
        }
        Ok(EntryEdit::Saved { text: next })
    }

    /// エントリの1つの項目の値を書き換える（[`set_field`]）。`seen` は、フロントが知っているディスクの内容。
    /// 外部で変わっていても、その項目が外部で変わっていなければ、今の内容に重ねて書く。その項目も外で
    /// 変わっていれば書かずに [`EntryEdit::Conflict`] を返す。
    /// 行コメント（`notes/comments.yaml`）を保存し、ファイル監視の自己変更通知を抑止する（T5-15）。
    pub fn set_comment(
        &mut self,
        line_id: &str,
        text: &str,
        kind: Option<&str>,
    ) -> Result<crate::comments::CommentsData, ProjectError> {
        self.set_comment_checked(line_id, text, kind, None)
    }

    /// 行コメントを楽観的競合検知＋出自更新（`ai` → `ai-edited` / 削除 → `human`）付きで保存する（T6-12、D105）。
    pub fn set_comment_checked(
        &mut self,
        line_id: &str,
        text: &str,
        kind: Option<&str>,
        expected_current: Option<Option<(&str, Option<&str>)>>,
    ) -> Result<crate::comments::CommentsData, ProjectError> {
        let key = crate::comments::normalize_line_id(line_id)?;
        let _file_lock = crate::comments::acquire_production_file_lock(
            &self.root,
            crate::comments::COMMENTS_FILE,
        )?;
        let prov = read_provenance(&self.root)?;
        let prior_prov = prov
            .latest_fields()
            .get(&(crate::comments::COMMENTS_FILE, key.as_str()))
            .map(|r| (*r).clone());
        let deleting = text.trim().is_empty();
        let needs_prov_write = match prior_prov.as_ref().map(|r| r.origin.as_str()) {
            Some(AI) => true,
            Some(AI_EDITED) => deleting,
            _ => false,
        };
        if needs_prov_write {
            preflight_provenance_writable(&self.root)?;
        }

        let outcome = crate::comments::set_comment_with_options(
            &self.root,
            line_id,
            text,
            kind,
            expected_current,
        )?;
        let Some(content) = outcome.written else {
            return Ok(outcome.data);
        };

        let new_comment = outcome.data.comments.get(&outcome.key);
        let changed = match (&outcome.previous, new_comment) {
            (None, None) => false,
            (Some(a), Some(b)) => a.text != b.text || a.kind != b.kind,
            _ => true,
        };
        let record = if changed {
            if deleting {
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin != HUMAN)
                    .map(|_| Record {
                        file: Some(crate::comments::COMMENTS_FILE.to_owned()),
                        key: Some(outcome.key.clone()),
                        origin: HUMAN.to_owned(),
                        at: provenance_now(),
                        ..Record::default()
                    })
            } else {
                let vhash = new_comment.map(|c| production_value_hash(&c.text));
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin == AI)
                    .map(|r| Record {
                        file: Some(crate::comments::COMMENTS_FILE.to_owned()),
                        key: Some(outcome.key.clone()),
                        origin: AI_EDITED.to_owned(),
                        task: r.task.clone(),
                        model: r.model.clone(),
                        at: provenance_now(),
                        value_hash: vhash,
                        ..Record::default()
                    })
            }
        } else {
            None
        };

        if let Some(rec) = record
            && let Err(err) = append_provenance(&self.root, &[rec])
        {
            let rb = match &outcome.before {
                Some(prev) => {
                    safe_rollback_write(&self.root, crate::comments::COMMENTS_FILE, &content, prev)
                }
                None => safe_rollback_remove(&self.root, crate::comments::COMMENTS_FILE, &content),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.moved_away.remove(crate::comments::COMMENTS_FILE);
        self.settings_written
            .insert(crate::comments::COMMENTS_FILE.to_owned(), content);
        Ok(outcome.data)
    }

    /// 新しい翻訳言語ファイル（`i18n/<lang>.yaml`）を作成し、自己変更通知を抑止する（T5-15）。
    pub fn create_language(
        &mut self,
        lang: &str,
    ) -> Result<crate::i18n::TranslationFile, ProjectError> {
        let lang = crate::i18n::ensure_canonical_lang(&self.root, lang)?;
        let rel = crate::i18n::lang_rel_path(&lang)?;
        let (data, written) = crate::i18n::create_language_with_text(&self.root, &lang)?;
        if let Some(content) = written {
            self.moved_away.remove(&rel);
            self.settings_written.insert(rel, content);
        }
        Ok(data)
    }

    /// 行訳（`i18n/<lang>.yaml`）を保存し、自己変更通知を抑止する（T5-15）。
    pub fn set_translation(
        &mut self,
        lang: &str,
        line_id: &str,
        text: &str,
    ) -> Result<crate::i18n::TranslationFile, ProjectError> {
        Ok(self
            .set_translation_checked(lang, line_id, text, None, None)?
            .file)
    }

    /// 行訳を、クリーンな章の `source_hash` 付与・楽観的競合検知・出自更新付きで保存する（T6-11、D105）。
    /// 対象章が未保存または競合中の場合は `source_hash` を付与せず `Unmeasured` として保存する。
    pub fn set_translation_checked(
        &mut self,
        lang: &str,
        line_id: &str,
        text: &str,
        ir: Option<&crate::ir::Ir>,
        expected_current: Option<Option<&str>>,
    ) -> Result<SetTranslationOutcome, ProjectError> {
        let lang = crate::i18n::ensure_canonical_lang(&self.root, lang)?;
        let rel = crate::i18n::lang_rel_path(&lang)?;
        let key = crate::comments::normalize_line_id(line_id)?;
        let _file_lock = crate::comments::acquire_production_file_lock(&self.root, &rel)?;
        let prov = read_provenance(&self.root)?;
        let prior_prov = prov
            .latest_fields()
            .get(&(rel.as_str(), key.as_str()))
            .map(|r| (*r).clone());
        let deleting = text.trim().is_empty();
        let needs_prov_write = match prior_prov.as_ref().map(|r| r.origin.as_str()) {
            Some(AI) => true,
            Some(AI_EDITED) => deleting,
            _ => false,
        };
        if needs_prov_write {
            preflight_provenance_writable(&self.root)?;
        }

        let mut dirty_chapter = false;
        let source_hash: Option<String> = if deleting {
            None
        } else if let Some(ir) = ir {
            let collected = crate::i18n::collect_project_lines(ir);
            if let Some(line) = collected.get(&key) {
                if self.has_unsaved_or_conflicted_chapter(&line.file) {
                    dirty_chapter = true;
                    None
                } else {
                    Some(line.source_hash.clone())
                }
            } else {
                None
            }
        } else {
            None
        };

        let outcome = crate::i18n::set_translation_with_options(
            &self.root,
            &lang,
            line_id,
            text,
            source_hash.as_deref(),
            expected_current,
        )?;
        let Some(content) = outcome.written else {
            return Ok(SetTranslationOutcome {
                file: outcome.data,
                measured: false,
                dirty_chapter,
            });
        };

        let new_text = outcome.data.entries.get(&outcome.key).map(String::as_str);
        let changed = outcome.previous_text.as_deref() != new_text;
        let record = if changed {
            if deleting {
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin != HUMAN)
                    .map(|_| Record {
                        file: Some(rel.clone()),
                        key: Some(outcome.key.clone()),
                        origin: HUMAN.to_owned(),
                        at: provenance_now(),
                        ..Record::default()
                    })
            } else {
                let vhash = new_text.map(production_value_hash);
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin == AI)
                    .map(|r| Record {
                        file: Some(rel.clone()),
                        key: Some(outcome.key.clone()),
                        origin: AI_EDITED.to_owned(),
                        task: r.task.clone(),
                        model: r.model.clone(),
                        at: provenance_now(),
                        value_hash: vhash,
                        ..Record::default()
                    })
            }
        } else {
            None
        };

        if let Some(rec) = record
            && let Err(err) = append_provenance(&self.root, &[rec])
        {
            let rb = match &outcome.before {
                Some(prev) => safe_rollback_write(&self.root, &rel, &content, prev),
                None => safe_rollback_remove(&self.root, &rel, &content),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.moved_away.remove(&rel);
        self.settings_written.insert(rel, content);
        Ok(SetTranslationOutcome {
            file: outcome.data,
            measured: source_hash.is_some(),
            dirty_chapter,
        })
    }

    /// AI 翻訳案を人間訳保護・楽観的競合検知・トランザクション補償付きで `i18n/<lang>.yaml` へ一括採用する（T6-11、D105）。
    pub fn adopt_translations(
        &mut self,
        ir: &crate::ir::Ir,
        lang: &str,
        items: &[TranslationAdoptItem],
        task: &str,
        model: &str,
    ) -> Result<TranslationAdoptReport, ProjectError> {
        let lang = crate::i18n::ensure_canonical_lang(&self.root, lang)?;
        let rel = crate::i18n::lang_rel_path(&lang)?;
        crate::comments::ensure_no_symlink_components(&self.root, &rel)?;
        let _file_lock = crate::comments::acquire_production_file_lock(&self.root, &rel)?;
        preflight_provenance_writable(&self.root)?;

        let (current_file, before_raw) =
            crate::i18n::read_translations_with_raw(&self.root, &lang)?;
        if let Some(problem) = &current_file.problem {
            return Err(ProjectError::Refused(format!(
                "{rel} が壊れているため採用できません：{problem}"
            )));
        }

        let mut seen_ids = BTreeSet::new();
        for item in items {
            let norm = crate::comments::normalize_line_id(&item.line_id)?;
            if !seen_ids.insert(norm.clone()) {
                return Err(ProjectError::Refused(format!(
                    "採用リクエストに行ID ^{norm} が重複しています"
                )));
            }
        }

        let prov = read_provenance(&self.root)?;
        let latest_fields = prov.latest_fields();
        let collected = crate::i18n::collect_project_lines(ir);

        let mut updates: Vec<(String, String, String)> = Vec::new();
        let mut applied = Vec::new();
        let mut skipped = Vec::new();
        let mut prior_provenance = Vec::new();
        let mut prov_records = Vec::new();
        let at = provenance_now();

        for item in items {
            let key = crate::comments::normalize_line_id(&item.line_id)?;
            if collected.duplicate_ids.contains(&key) {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "duplicate_line_id".to_owned(),
                    reason: "作品内で重複している行IDのため採用しませんでした".to_owned(),
                });
                continue;
            }
            let Some(line) = collected.get(&key) else {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "missing_line".to_owned(),
                    reason: "本文に存在しない行IDのため採用しませんでした".to_owned(),
                });
                continue;
            };
            if self.has_unsaved_or_conflicted_chapter(&line.file) {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "dirty_chapter".to_owned(),
                    reason: format!(
                        "{} に未保存の編集または外部変更との競合があるため採用しませんでした。保存してからやり直してください",
                        line.file
                    ),
                });
                continue;
            }
            if item.text.trim().is_empty() {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "empty_text".to_owned(),
                    reason: "訳文が空のため採用しませんでした".to_owned(),
                });
                continue;
            }
            if line.source_hash != item.expected_source_hash {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "source_changed".to_owned(),
                    reason: "生成後に原文が変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }
            let live_text = current_file.entries.get(&key).map(String::as_str);
            if live_text != item.expected_current_text.as_deref() {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "concurrent_edit".to_owned(),
                    reason: "生成後に訳文が別操作で変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }

            let state = crate::i18n::classify_translation_line(
                line,
                &current_file,
                &collected.duplicate_ids,
            );
            let prior_rec = latest_fields.get(&(rel.as_str(), key.as_str())).copied();
            let eff_origin = live_text.and_then(|t| effective_production_origin(prior_rec, t));
            if let Some(expected_orig) = item.expected_origin.as_deref()
                && eff_origin != Some(expected_orig)
            {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "origin_changed".to_owned(),
                    reason: "生成後に訳文の出自が変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }
            // 訳文も source_hash も現行と完全一致する no-op はスキップし、出自汚染や Undo 失敗を防ぐ。
            let live_hash = current_file.source_hashes.get(&key).map(String::as_str);
            if live_text == Some(item.text.as_str()) && live_hash == Some(line.source_hash.as_str())
            {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "unchanged".to_owned(),
                    reason: "現行の訳文および原文ハッシュと同一のため変更をスキップしました"
                        .to_owned(),
                });
                continue;
            }

            let allowed_without_confirm = live_text.is_none()
                || (state == crate::i18n::TranslationLineState::Stale && eff_origin == Some(AI));
            if !allowed_without_confirm && !item.allow_replace_protected {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "protected_translation".to_owned(),
                    reason: "既存の訳文（人手・編集済み・未計測・最新訳）を保護するため明示確認なしには上書きしませんでした".to_owned(),
                });
                continue;
            }

            let next_origin = if item.edited_by_user { AI_EDITED } else { AI };
            prior_provenance.push(PriorFieldProvenance {
                file: rel.clone(),
                key: key.clone(),
                origin: prior_rec.map(|r| r.origin.clone()),
                task: prior_rec.map(|r| r.task.clone()).unwrap_or_default(),
                model: prior_rec.map(|r| r.model.clone()).unwrap_or_default(),
                value_hash: prior_rec.and_then(|r| r.value_hash.clone()),
            });
            prov_records.push(Record {
                file: Some(rel.clone()),
                key: Some(key.clone()),
                origin: next_origin.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                value_hash: Some(production_value_hash(&item.text)),
                ..Record::default()
            });
            updates.push((key.clone(), item.text.clone(), line.source_hash.clone()));
            applied.push(key);
        }

        if updates.is_empty() {
            return Ok(TranslationAdoptReport {
                lang,
                file: rel,
                applied,
                skipped,
                change: None,
                prior_provenance: Vec::new(),
                translation_file: current_file,
            });
        }

        let (translation_file, before, after) = crate::i18n::apply_translations_batch(
            &self.root,
            &lang,
            &updates,
            Some(before_raw.as_deref()),
        )?;

        if let Err(err) = append_provenance(&self.root, &prov_records) {
            let rb = match &before {
                Some(prev) => safe_rollback_write(&self.root, &rel, &after, prev),
                None => safe_rollback_remove(&self.root, &rel, &after),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.moved_away.remove(&rel);
        self.settings_written.insert(rel.clone(), after.clone());
        Ok(TranslationAdoptReport {
            lang,
            file: rel.clone(),
            applied,
            skipped,
            change: Some(FileChange {
                path: rel,
                before,
                after: Some(after),
            }),
            prior_provenance,
            translation_file,
        })
    }

    /// AI 収録演技メモ案を既存メモ保護（`SkipIfExists` / 冪等 `Append`＋混合出自 / 明示 `Replace`）・
    /// 楽観的競合検知・トランザクション補償付きで `notes/comments.yaml` へ一括採用する（T6-12、D105）。
    pub fn adopt_comments(
        &mut self,
        ir: &crate::ir::Ir,
        items: &[CommentAdoptItem],
        task: &str,
        model: &str,
    ) -> Result<CommentAdoptReport, ProjectError> {
        let rel = crate::comments::COMMENTS_FILE;
        crate::comments::ensure_no_symlink_components(&self.root, rel)?;
        let _file_lock = crate::comments::acquire_production_file_lock(&self.root, rel)?;
        preflight_provenance_writable(&self.root)?;

        let (current_data, before_raw) = crate::comments::read_comments_with_raw(&self.root);
        if let Some(problem) = &current_data.problem {
            return Err(ProjectError::Refused(format!(
                "{rel} が壊れているため採用できません：{problem}"
            )));
        }

        let mut seen_ids = BTreeSet::new();
        for item in items {
            let norm = crate::comments::normalize_line_id(&item.line_id)?;
            if !seen_ids.insert(norm.clone()) {
                return Err(ProjectError::Refused(format!(
                    "採用リクエストに行ID ^{norm} が重複しています"
                )));
            }
        }

        let prov = read_provenance(&self.root)?;
        let latest_fields = prov.latest_fields();
        let collected = crate::i18n::collect_project_lines(ir);

        let mut updates: Vec<(String, String, Option<String>)> = Vec::new();
        let mut applied = Vec::new();
        let mut skipped = Vec::new();
        let mut prior_provenance = Vec::new();
        let mut prov_records = Vec::new();
        let at = provenance_now();

        for item in items {
            let key = crate::comments::normalize_line_id(&item.line_id)?;
            if collected.duplicate_ids.contains(&key) {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "duplicate_line_id".to_owned(),
                    reason: "作品内で重複している行IDのため採用しませんでした".to_owned(),
                });
                continue;
            }
            let Some(line) = collected.get(&key) else {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "missing_line".to_owned(),
                    reason: "本文に存在しない行IDのため採用しませんでした".to_owned(),
                });
                continue;
            };
            if self.has_unsaved_or_conflicted_chapter(&line.file) {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "dirty_chapter".to_owned(),
                    reason: format!(
                        "{} に未保存の編集または外部変更との競合があるため採用しませんでした。保存してからやり直してください",
                        line.file
                    ),
                });
                continue;
            }
            let clean_text = item.text.trim();
            if clean_text.is_empty() {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "empty_text".to_owned(),
                    reason: "メモ内容が空のため採用しませんでした".to_owned(),
                });
                continue;
            }
            if line.source_hash != item.expected_source_hash {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "source_changed".to_owned(),
                    reason: "生成後に原文が変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }

            let existing = current_data.comments.get(&key);
            let live_text = existing.map(|c| c.text.as_str());
            let live_kind = existing.and_then(|c| c.kind.as_deref());
            if live_text != item.expected_existing_text.as_deref()
                || live_kind != item.expected_existing_kind.as_deref()
            {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "concurrent_edit".to_owned(),
                    reason: "生成後に行コメントが別操作で変更されているため採用しませんでした"
                        .to_owned(),
                });
                continue;
            }

            let prior_rec = latest_fields.get(&(rel, key.as_str())).copied();
            let eff_origin = existing.and_then(|c| effective_production_origin(prior_rec, &c.text));
            let default_kind = item
                .kind
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("収録")
                .to_owned();

            let (final_text, final_kind, base_origin) = match existing {
                None => (clean_text.to_owned(), Some(default_kind), AI),
                Some(prev) => match item.mode {
                    crate::comments::CommentAdoptMode::SkipIfExists => {
                        skipped.push(CommentAdoptSkip {
                            line_id: key,
                            code: "already_has_comment".to_owned(),
                            reason: "既存メモを保護するためスキップしました".to_owned(),
                        });
                        continue;
                    }
                    crate::comments::CommentAdoptMode::Append => {
                        let Some((merged_text, merged_kind)) =
                            crate::comments::merge_append_comment(prev, clean_text)
                        else {
                            skipped.push(CommentAdoptSkip {
                                line_id: key,
                                code: "already_present".to_owned(),
                                reason: "同じ内容のメモが既に含まれているためスキップしました"
                                    .to_owned(),
                            });
                            continue;
                        };
                        let origin = if eff_origin == Some(AI) {
                            AI
                        } else {
                            AI_EDITED
                        };
                        (merged_text, merged_kind, origin)
                    }
                    crate::comments::CommentAdoptMode::Replace => {
                        (clean_text.to_owned(), Some(default_kind), AI)
                    }
                },
            };

            // 現行メモと本文・種別ともに同一の no-op 置換はスキップし、出自汚染や Undo 失敗を防ぐ。
            if let Some(prev) = existing
                && prev.text == final_text
                && prev.kind == final_kind
            {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "unchanged".to_owned(),
                    reason: "現行の行メモと同一内容のため変更をスキップしました".to_owned(),
                });
                continue;
            }

            let next_origin = if item.edited_by_user {
                AI_EDITED
            } else {
                base_origin
            };

            prior_provenance.push(PriorFieldProvenance {
                file: rel.to_owned(),
                key: key.clone(),
                origin: prior_rec.map(|r| r.origin.clone()),
                task: prior_rec.map(|r| r.task.clone()).unwrap_or_default(),
                model: prior_rec.map(|r| r.model.clone()).unwrap_or_default(),
                value_hash: prior_rec.and_then(|r| r.value_hash.clone()),
            });
            prov_records.push(Record {
                file: Some(rel.to_owned()),
                key: Some(key.clone()),
                origin: next_origin.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                value_hash: Some(production_value_hash(&final_text)),
                ..Record::default()
            });
            updates.push((key.clone(), final_text, final_kind));
            applied.push(key);
        }

        if updates.is_empty() {
            return Ok(CommentAdoptReport {
                file: rel.to_owned(),
                applied,
                skipped,
                change: None,
                prior_provenance: Vec::new(),
                comments_data: current_data,
            });
        }

        let (comments_data, before, after) = crate::comments::apply_comments_batch(
            &self.root,
            &updates,
            Some(before_raw.as_deref()),
        )?;

        if let Err(err) = append_provenance(&self.root, &prov_records) {
            let rb = match &before {
                Some(prev) => safe_rollback_write(&self.root, rel, &after, prev),
                None => safe_rollback_remove(&self.root, rel, &after),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.moved_away.remove(rel);
        self.settings_written.insert(rel.to_owned(), after.clone());
        Ok(CommentAdoptReport {
            file: rel.to_owned(),
            applied,
            skipped,
            change: Some(FileChange {
                path: rel.to_owned(),
                before,
                after: Some(after),
            }),
            prior_provenance,
            comments_data,
        })
    }

    /// 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）の AI 採用を 1 手 Undo し、
    /// `ai/provenance.jsonl` の該当キー出自も巻き戻す（T6-11・T6-12、D105）。
    pub fn restore_production_file(
        &mut self,
        change: &FileChange,
        prior_provenance: &[PriorFieldProvenance],
    ) -> Result<(), ProjectError> {
        let refused = ProjectError::Refused;
        let path_str = change.path.as_str();
        if !is_production_file(path_str) {
            return Err(refused(format!(
                "{path_str} は翻訳・行コメントファイルではないため戻せません"
            )));
        }
        let Some(after) = change.after.as_deref() else {
            return Err(refused(format!(
                "{path_str} の変更後の内容が無いため戻せません"
            )));
        };

        let full = crate::comments::ensure_no_symlink_components(&self.root, path_str)?;
        let _file_lock = crate::comments::acquire_production_file_lock(&self.root, path_str)?;
        preflight_provenance_writable(&self.root)?;

        // 1. 変更前後のキー差分を算出し、未変更キーへの出自偽造・必須キーの欠落を防ぐ。
        let changed_keys = production_changed_keys(path_str, change.before.as_deref(), after)?;

        // 2. 現行ディスクが `after` と完全一致することと書き込み権限を検証する。
        match read_disk(&full) {
            Disk::Text(on_disk) if on_disk == after => {}
            Disk::Unreadable => {
                return Err(refused(format!("{path_str} を読めないので、戻せません")));
            }
            _ => {
                return Err(refused(format!(
                    "{path_str} が採用後に変更されているため、取り消せませんでした"
                )));
            }
        }
        if fs::metadata(&full).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &full,
                io::ErrorKind::PermissionDenied,
                "読み取り専用のファイルのため戻せません",
            ));
        }

        // 3. `prior_provenance` を厳格検証して復元レコードを構築する（重複禁止・変更全キー網羅必須）。
        let at = provenance_now();
        let mut records = Vec::new();
        let mut covered = BTreeSet::new();
        for prior in prior_provenance {
            if prior.file != path_str {
                return Err(refused(format!(
                    "取り消し対象外のファイル {} の出自は復元できません",
                    prior.file
                )));
            }
            if prior.key.is_empty() || prior.key.chars().any(char::is_control) {
                return Err(refused("出自の項目名が不正です".to_owned()));
            }
            if let Some(origin) = prior.origin.as_deref()
                && !matches!(origin, HUMAN | AI | AI_EDITED)
            {
                return Err(refused(format!("知らない出自「{origin}」は復元できません")));
            }
            if !changed_keys.contains(&prior.key) {
                return Err(refused(format!(
                    "{path_str} の項目 {} は変更されていないため出自を復元できません",
                    prior.key
                )));
            }
            if !covered.insert(prior.key.as_str()) {
                return Err(refused(format!(
                    "{path_str} の項目 {} の出自復元情報が重複しています",
                    prior.key
                )));
            }
            let (origin, task, model, value_hash) = match prior.origin.as_deref() {
                None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new(), None),
                Some(AI) => (
                    AI.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                    prior.value_hash.clone(),
                ),
                Some(AI_EDITED) => (
                    AI_EDITED.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                    prior.value_hash.clone(),
                ),
                Some(_) => unreachable!(),
            };
            records.push(Record {
                file: Some(path_str.to_owned()),
                key: Some(prior.key.clone()),
                origin,
                task,
                model,
                at: at.clone(),
                value_hash,
                ..Record::default()
            });
        }
        if covered.len() != changed_keys.len() {
            return Err(refused(format!(
                "{path_str} の変更された全項目（{}件）の出自復元情報が揃っていないため戻せません",
                changed_keys.len()
            )));
        }

        // 4. ファイルを `before` へ戻す（新規作成時はファイル削除）。
        match change.before.as_deref() {
            Some(before) => write_source(&self.root, path_str, before)?,
            None => fs::remove_file(&full).map_err(|source| ProjectError::Write {
                path: full.clone(),
                source,
            })?,
        }

        // 5. 出自を巻き戻す。失敗した場合は `after` へ対称ロールバックする。
        if !records.is_empty()
            && let Err(err) = append_provenance(&self.root, &records)
        {
            let rb = match change.before.as_deref() {
                Some(before) => safe_rollback_write(&self.root, path_str, before, after),
                None => match read_disk(&full) {
                    Disk::Missing => {
                        write_source(&self.root, path_str, after).map_err(|e| e.to_string())
                    }
                    _ => Err(format!(
                        "{path_str} が外部で再作成されたため自動巻き戻しを中止しました"
                    )),
                },
            };
            if let Err(rb_err) = rb {
                return Err(refused(format!(
                    "出自の復元に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        // 6. 監視抑制状態を対称更新（新規作成の取消時は自己削除を `moved_away` へ登録して偽警告を防ぐ）。
        match change.before.as_deref() {
            Some(before) => {
                self.moved_away.remove(path_str);
                self.settings_written
                    .insert(path_str.to_owned(), before.to_owned());
            }
            None => {
                self.settings_written.remove(path_str);
                self.moved_away.insert(path_str.to_owned());
            }
        }
        Ok(())
    }

    /// エントリの1つの項目を書き換える（人の編集として `ai-edited` を記録する）。
    pub fn set_entry_field(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_field_inner(file, key, value, seen, true)
    }

    /// 外部エージェント（MCP 等）による項目更新。人の編集（`ai-edited`）は記録しない。
    pub(crate) fn set_entry_field_as_agent(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_field_inner(file, key, value, seen, false)
    }

    fn set_entry_field_inner(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
        record_human_edit: bool,
    ) -> Result<EntryEdit, ProjectError> {
        let path = self.entry_path(file)?;
        let current = self.read_settings_file(&path)?;
        if current != seen {
            let before = front_fields(seen).ok().and_then(|f| f.get(key).cloned());
            let now = front_fields(&current)
                .ok()
                .and_then(|f| f.get(key).cloned());
            if before != now {
                return Ok(EntryEdit::Conflict { text: current });
            }
        }
        match set_field(&current, key, value) {
            Ok(text) => {
                self.write_settings_file(file, &text)?;
                if record_human_edit {
                    self.record_edited_ai_fields(file, &current, &text);
                }
                Ok(EntryEdit::Saved { text })
            }
            Err(e) => Ok(EntryEdit::Unsupported {
                message: e.to_string(),
            }),
        }
    }

    /// エントリの本文（フロントマターの後ろ）を書き換える。外部で変わっていても、本文が外部で変わっていなければ
    /// 今の内容に重ねて書く。本文も外部で変わっていれば書かずに [`EntryEdit::Conflict`] を返す。
    pub fn set_entry_body(
        &mut self,
        file: &str,
        body: &str,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_body_inner(file, body, seen, true)
    }

    /// 外部エージェント（MCP 等）による本文更新。人の編集（`ai-edited`）は記録しない。
    pub(crate) fn set_entry_body_as_agent(
        &mut self,
        file: &str,
        body: &str,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_body_inner(file, body, seen, false)
    }

    fn set_entry_body_inner(
        &mut self,
        file: &str,
        body: &str,
        seen: &str,
        record_human_edit: bool,
    ) -> Result<EntryEdit, ProjectError> {
        let path = self.entry_path(file)?;
        let current = self.read_settings_file(&path)?;
        if has_unterminated_front(&current) {
            return Ok(EntryEdit::Unsupported {
                message: "フロントマターが閉じられていないため本文を更新できません".to_owned(),
            });
        }
        let mut body = body.to_owned();
        if current != seen && body_of(&current) != body_of(seen) {
            // 外部でも本文が変わった：3方向でマージし（T2-7、D058）、競合しなければ書く。
            let lf = |text: &str| text.replace("\r\n", "\n");
            let merged = merge_text(&lf(body_of(seen)), &lf(&body), &lf(body_of(&current)));
            match merged.resolve(&[]) {
                Some(text) => body = text,
                None => return Ok(EntryEdit::Conflict { text: current }),
            }
        }
        let orig_has_front = has_front(&current);
        let orig_fields = if orig_has_front {
            front_fields(&current).ok()
        } else {
            None
        };
        let text = set_body(&current, &body);
        if has_unterminated_front(&text)
            || has_front(&text) != orig_has_front
            || (orig_has_front && orig_fields.is_some() && front_fields(&text).ok() != orig_fields)
        {
            return Ok(EntryEdit::Unsupported {
                message: "本文の書き換えでフロントマター構造が変わるため保存を中止しました"
                    .to_owned(),
            });
        }
        self.write_settings_file(file, &text)?;
        if record_human_edit {
            self.record_edited_ai_fields(file, &current, &text);
        }
        Ok(EntryEdit::Saved { text })
    }

    /// エントリのファイル全体を書く（ソース表示）。`seen` が今の内容と違えば（外部で変わった）、書かずに
    /// [`EntryEdit::Conflict`] を返す。`seen` が `None` なら上書きする（人が「上書きする」を選んだ）。
    /// 改行は、今のファイルの改行にそろえる（画面の入力欄は `\n` で返すため）。
    pub fn write_entry_source(
        &mut self,
        file: &str,
        text: &str,
        seen: Option<&str>,
    ) -> Result<EntryEdit, ProjectError> {
        let path = self.entry_path(file)?;
        let current = self.read_settings_file(&path)?;
        if seen.is_some_and(|seen| seen != current) {
            return Ok(EntryEdit::Conflict { text: current });
        }
        let text = same_newlines(&current, text);
        self.write_settings_file(file, &text)?;
        self.record_edited_ai_fields(file, &current, &text);
        Ok(EntryEdit::Saved { text })
    }

    /// エントリを新しく作る：`bible/entries/<型>/<id>.md` に、`id` と `name` だけのフロントマターを書き、
    /// 設定を読み直す。型は型定義のある型か、キャラクターの型。`id` は英数字と `_`（変数の名前空間や
    /// 立ち絵の差分のキーにもなるため）。書いたファイルのパスを返す。
    pub fn create_entry(
        &mut self,
        type_id: &str,
        id: &str,
        name: &str,
    ) -> Result<String, ProjectError> {
        self.create_entry_with_body(type_id, id, name, "")
    }

    /// エントリを新しく作り、本文（フロントマターの後ろ）に `body` を書く（[`Self::create_entry`]）。
    fn create_entry_with_body(
        &mut self,
        type_id: &str,
        id: &str,
        name: &str,
        body: &str,
    ) -> Result<String, ProjectError> {
        let file = self.check_new_entry(type_id, id, name, false)?;
        let dir = format!("bible/entries/{type_id}");
        let invalid =
            |message: &str| error(&self.root.join(&dir), io::ErrorKind::InvalidInput, message);
        let name = name.trim();
        // `0x1F`・`1e3`・`null` のように、素のままでは文字列として読めないIDは引用して書く。
        let text = set_field(
            &format!("---\nid: {}\n---\n", yaml_scalar(id)),
            "name",
            &serde_json::Value::String(name.to_owned()),
        )
        .map_err(|e| invalid(&e.to_string()))?;
        let text = if body.is_empty() {
            text
        } else {
            set_body(&text, body)
        };
        let folder = self.root.join(&dir);
        crate::project::ensure_inside_root(&self.root, &folder)?;
        fs::create_dir_all(&folder).map_err(|source| ProjectError::Write {
            path: folder,
            source,
        })?;
        self.write_settings_file(&file, &text)?;
        self.reset_stale_fields(&file);
        Ok(file)
    }

    /// 新しいエントリを作れるかを確認し、書くパスを返す（[`Self::create_entry`]）。`type_to_come` なら、型の定義が
    /// まだ無くてもよい（伏線への昇格で、標準の定義を先に作るとき）。
    fn check_new_entry(
        &self,
        type_id: &str,
        id: &str,
        name: &str,
        type_to_come: bool,
    ) -> Result<String, ProjectError> {
        let bible = &self.project.bible;
        let dir = format!("bible/entries/{type_id}");
        let invalid =
            |message: &str| error(&self.root.join(&dir), io::ErrorKind::InvalidInput, message);
        let known = type_to_come
            || bible.types.iter().any(|t| t.id == type_id)
            || type_id == bible.character_type();
        if !known || type_id.is_empty() || type_id.starts_with('.') || type_id.contains(['/', '\\'])
        {
            return Err(invalid("型の定義（bible/types/<型>.yaml）の無い型です"));
        }
        if id.is_empty()
            || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || crate::i18n::is_windows_reserved_name(id)
        {
            return Err(invalid(
                "IDは英数字と _ で書きます（Windows 予約名は使えません）",
            ));
        }
        let name = name.trim();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(invalid("名前が空か、改行を含んでいます"));
        }
        let file = format!("{dir}/{id}.md");
        let path = self.root.join(&file);
        let taken = bible
            .entries
            .iter()
            .any(|e| e.type_id == type_id && e.id == id);
        if taken || path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "同じIDのエントリがあります",
            ));
        }
        Ok(file)
    }

    /// `variables.yaml` の内容（無ければ `None`）。
    pub fn variables_text(&self) -> Result<Option<String>, ProjectError> {
        let path = self.root.join(VARIABLES_FILE);
        match read_disk(&path) {
            Disk::Text(text) => Ok(Some(text)),
            Disk::Missing => Ok(None),
            Disk::Unreadable => Err(error(
                &path,
                io::ErrorKind::InvalidData,
                "UTF-8で読めません",
            )),
        }
    }

    /// `variables.yaml` を書く（変数の宣言はテキストで直す。フォームはフェーズ2）。`seen` が今の内容（無ければ
    /// 空の文字列）と違えば、書かずに [`EntryEdit::Conflict`] を返す。`None` なら上書きする。
    pub fn write_variables(
        &mut self,
        text: &str,
        seen: Option<&str>,
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.variables_text()?.unwrap_or_default();
        if seen.is_some_and(|seen| seen != current) {
            return Ok(EntryEdit::Conflict { text: current });
        }
        let text = same_newlines(&current, text);
        self.write_settings_file(VARIABLES_FILE, &text)?;
        Ok(EntryEdit::Saved { text })
    }

    /// 変数の宣言の1つの項目を直す（フォーム。T2-10、D061）。`seen` は画面が知っている内容で、外部で変わって
    /// いても、その宣言のその項目が外部で変わっていなければ、今の内容に重ねて書く。変わっていれば
    /// [`EntryEdit::Conflict`]。直したキーの行のほかを変えずに書けなければ [`EntryEdit::Unsupported`]。
    pub fn set_variable_field(
        &mut self,
        key: &str,
        field: &str,
        value: &serde_json::Value,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.variables_text()?.unwrap_or_default();
        if current != seen {
            let of = |text: &str| -> Option<serde_json::Value> {
                let doc: yaml_serde::Value = yaml_serde::from_str(without_bom(text)).ok()?;
                let doc = serde_json::to_value(doc).ok()?;
                let bare = key.strip_prefix("flag.").unwrap_or(key);
                doc.get(key)
                    .or_else(|| doc.get(bare))
                    .and_then(|d| d.get(field))
                    .cloned()
            };
            if of(seen) != of(&current) {
                return Ok(EntryEdit::Conflict { text: current });
            }
        }
        match set_decl_field(&current, key, field, value) {
            Ok(text) => {
                self.write_settings_file(VARIABLES_FILE, &text)?;
                Ok(EntryEdit::Saved { text })
            }
            Err(e) => Ok(EntryEdit::Unsupported {
                message: e.to_string(),
            }),
        }
    }

    /// `project.toml` のキーを直す（環境設定の「この作品」のページ。T4-25）。コメントと並びを残し、正しくない値や、
    /// 書くと新しい診断が出る内容は書かずに `Unsupported` で理由を返す（[`crate::projectedit`]）。書いたら設定を
    /// 読み直す（台詞の括弧が変われば、本文の読み方も変わる）。
    pub fn set_project_settings(
        &mut self,
        edits: &[SettingEdit],
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.read_settings_file(&self.root.join("project.toml"))?;
        match edit_project_toml(&current, edits) {
            Ok(text) => {
                self.write_settings_file("project.toml", &text)?;
                Ok(EntryEdit::Saved { text })
            }
            Err(message) => Ok(EntryEdit::Unsupported { message }),
        }
    }

    /// 変数を宣言する（フォーム。T2-10、D061）。ファイルが無ければ作る。
    pub fn add_variable(
        &mut self,
        key: &str,
        ty: &str,
        values: &[String],
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.variables_text()?.unwrap_or_default();
        let text = add_decl(&current, key, ty, values).map_err(ProjectError::Refused)?;
        self.write_settings_file(VARIABLES_FILE, &text)?;
        Ok(EntryEdit::Saved { text })
    }

    /// 型定義のファイルのパス（`bible/types/<型>.yaml`）。型のIDが正しくなければ拒否する。
    fn type_path(&self, type_id: &str) -> Result<String, ProjectError> {
        if type_id.is_empty()
            || type_id.starts_with('.')
            || type_id.contains(['/', '\\'])
            || !type_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(ProjectError::Refused(
                "型のIDは英数字と _ で書きます".to_owned(),
            ));
        }
        Ok(format!("bible/types/{type_id}.yaml"))
    }

    /// 型定義のファイルの内容（T2-10）。
    pub fn type_text(&self, type_id: &str) -> Result<String, ProjectError> {
        let file = self.type_path(type_id)?;
        self.read_settings_file(&self.root.join(file))
    }

    /// 型定義を編集する（フォーム。T2-10、D061。[`crate::typedef`]）。`seen` が今の内容と違えば（外部で変わった）
    /// 書かずに [`EntryEdit::Conflict`]。直した行のほかを変えずに書けなければ [`EntryEdit::Unsupported`]。
    pub fn edit_type(
        &mut self,
        type_id: &str,
        edit: &TypeEdit,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        let file = self.type_path(type_id)?;
        let current = self.read_settings_file(&self.root.join(&file))?;
        if current != seen {
            return Ok(EntryEdit::Conflict { text: current });
        }
        match edit_type(&current, edit) {
            Ok(text) => {
                self.write_settings_file(&file, &text)?;
                Ok(EntryEdit::Saved { text })
            }
            Err(e) => Ok(EntryEdit::Unsupported {
                message: e.to_string(),
            }),
        }
    }

    /// 型を作る（`bible/types/<型>.yaml`。T2-10）。もうあれば拒否する。`source` が空の型なら名前と空の `fields:` を、
    /// 型のテンプレートか今ある型なら、その内容を名前を替えて `builtin` を除いてコピーする（T4-9、D082。元とはつながら
    /// ない）。コピーした内容は書く前に読み直し、元と同じ項目を読めることを確認する。
    pub fn create_type(
        &mut self,
        type_id: &str,
        name: &str,
        source: &TypeSource,
    ) -> Result<String, ProjectError> {
        let file = self.type_path(type_id)?;
        let name = name.trim();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(ProjectError::Refused("型の名前を1行で書きます".to_owned()));
        }
        let path = self.root.join(&file);
        if path.exists() || self.project.bible.types.iter().any(|t| t.id == type_id) {
            return Err(ProjectError::Refused(format!(
                "型 {type_id} はもうあります"
            )));
        }
        let text = match source {
            TypeSource::Empty => format!("name: {}\nfields:\n", yaml_scalar(name)),
            TypeSource::Template { id } => {
                let template = crate::scaffold::type_template(id).ok_or_else(|| {
                    ProjectError::Refused(format!("型のテンプレート {id} はありません"))
                })?;
                let char_type = self.project.bible.character_type();
                let source_text =
                    if id == crate::relations::RELATIONSHIP_TYPE && char_type != "character" {
                        template
                            .text
                            .replace("ref<character>", &format!("ref<{char_type}>"))
                    } else {
                        template.text.to_owned()
                    };
                copied_type(&source_text, type_id, name)?
            }
            TypeSource::Type { id } => {
                let source_path = self.root.join(self.type_path(id)?);
                if !source_path.is_file() {
                    return Err(ProjectError::Refused(format!(
                        "型 {id} の定義（bible/types/{id}.yaml）がありません"
                    )));
                }
                let source_text = self.read_settings_file(&source_path)?;
                copied_type(&source_text, type_id, name)?
            }
        };
        let dir = self.root.join("bible/types");
        fs::create_dir_all(&dir).map_err(|source| ProjectError::Write { path: dir, source })?;
        self.write_settings_file(&file, &text)?;
        Ok(file)
    }

    /// 相関図から新しい関係エントリを原子的に作成する（T5-14、D100）。
    /// 関係型がまだ無ければ標準テンプレートから型も同時に作成し（カスタムキャラ型 ID も自動反映）、
    /// 途中で失敗した場合は作成した型ファイルを巻き戻す。
    #[allow(clippy::too_many_arguments)]
    pub fn create_relationship(
        &mut self,
        id: &str,
        from: &str,
        to: &str,
        kind: &str,
        from_view: Option<&str>,
        to_view: Option<&str>,
    ) -> Result<String, ProjectError> {
        let char_type = self.project.bible.character_type().to_owned();
        let char_name = |cid: &str| -> Option<String> {
            self.project
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == char_type && e.id == cid)
                .map(|e| {
                    e.fields
                        .get("name")
                        .and_then(crate::bible::scalar_text)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| e.id.clone())
                })
        };
        let Some(from_name) = char_name(from) else {
            return Err(ProjectError::Refused(format!(
                "人物 {from} が設定DBに見つかりません"
            )));
        };
        let Some(to_name) = char_name(to) else {
            return Err(ProjectError::Refused(format!(
                "相手 {to} が設定DBに見つかりません"
            )));
        };

        let existing_rel_type = self
            .project
            .bible
            .types
            .iter()
            .find(|t| {
                t.id == crate::relations::RELATIONSHIP_TYPE
                    && crate::relations::is_relationship_type(t, &char_type)
            })
            .or_else(|| {
                self.project
                    .bible
                    .types
                    .iter()
                    .find(|t| crate::relations::is_relationship_type(t, &char_type))
            })
            .map(|t| t.id.clone());

        let (type_id, needs_type) = match existing_rel_type {
            Some(tid) => (tid, false),
            None => (crate::relations::RELATIONSHIP_TYPE.to_owned(), true),
        };

        let entry_name = format!("{from_name}と{to_name}");
        // ディスクへ書き込む前に ID 重複・書式・パス安全性をすべて検証する。
        let file = self.check_new_entry(&type_id, id, &entry_name, needs_type)?;
        let dir = format!("bible/entries/{type_id}");
        let invalid =
            |message: &str| error(&self.root.join(&dir), io::ErrorKind::InvalidInput, message);

        let mut text = format!("---\nid: {}\n---\n", yaml_scalar(id));
        let mut pairs: Vec<(&str, String)> = vec![
            ("name", entry_name),
            ("from", from.to_owned()),
            ("to", to.to_owned()),
        ];
        if !kind.trim().is_empty() {
            pairs.push(("kind", kind.trim().to_owned()));
        }
        if let Some(v) = from_view.map(str::trim).filter(|s| !s.is_empty()) {
            pairs.push(("from_view", v.to_owned()));
        }
        if let Some(v) = to_view.map(str::trim).filter(|s| !s.is_empty()) {
            pairs.push(("to_view", v.to_owned()));
        }
        for (k, v) in pairs {
            text = set_field(&text, k, &serde_json::Value::String(v))
                .map_err(|e| invalid(&e.to_string()))?;
        }

        // 必要なら型を先に作る（失敗時やエントリ書込失敗時は型ファイルを巻き戻す）。
        let created_type_file = if needs_type {
            Some(self.create_type(
                &type_id,
                "関係",
                &TypeSource::Template {
                    id: crate::relations::RELATIONSHIP_TYPE.to_owned(),
                },
            )?)
        } else {
            None
        };

        let folder = self.root.join(&dir);
        let write_result = fs::create_dir_all(&folder)
            .map_err(|source| ProjectError::Write {
                path: folder,
                source,
            })
            .and_then(|()| self.write_settings_file(&file, &text));

        if let Err(err) = write_result {
            if let Some(type_file) = created_type_file {
                let _ = fs::remove_file(self.root.join(&type_file));
                let _ = self.reload_settings();
            }
            return Err(err);
        }
        self.reset_stale_fields(&file);
        Ok(file)
    }

    // ---- 素材カタログ（T2-3、D054） ----

    /// 素材カタログのテキスト（無ければ `None`）。
    pub fn catalog_text(&self) -> Result<Option<String>, ProjectError> {
        let path = self.root.join(CATALOG_FILE);
        match read_disk(&path) {
            Disk::Text(text) => Ok(Some(text)),
            Disk::Missing => Ok(None),
            Disk::Unreadable => Err(error(
                &path,
                io::ErrorKind::InvalidData,
                "UTF-8で読めません",
            )),
        }
    }

    /// 今のカタログに `edit` を適用して書く（無ければ作る）。変わらなければ書かない。外部の変更と競合しないよう、
    /// いつも今のディスクの内容に適用する（足すか1行を差し替えるだけで、ほかの行は変えないため）。
    fn edit_catalog(
        &mut self,
        edit: impl FnOnce(&str) -> Result<String, CatalogEditError>,
    ) -> Result<CatalogEdit, ProjectError> {
        let current = self.catalog_text()?.unwrap_or_default();
        let text = match edit(&current) {
            Ok(text) => text,
            Err(e) => {
                return Ok(CatalogEdit::Unsupported {
                    message: e.message(),
                });
            }
        };
        if text == current {
            return Ok(CatalogEdit::Unchanged);
        }
        let dir = self.root.join("assets");
        fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
            path: dir.clone(),
            source,
        })?;
        let catalog_path = self.root.join(CATALOG_FILE);
        self.ensure_inside_root(&catalog_path)?;
        let had_file = catalog_path.exists();
        write_source(&self.root, CATALOG_FILE, &text)?;
        if let Err(err) = self.reload_settings() {
            if had_file {
                let _ = write_source(&self.root, CATALOG_FILE, &current);
            } else {
                let _ = fs::remove_file(&catalog_path);
            }
            let _ = self.reload_settings();
            return Err(err);
        }
        self.settings_written
            .insert(CATALOG_FILE.to_owned(), text.clone());
        Ok(CatalogEdit::Saved { text })
    }

    /// カタログに意味名を足す（仮素材。[`add_entry`]）。まとめて足し、1回だけ書く。立ち絵の差分は、
    /// キャラクターが設定DBにあるときだけ足す。
    pub fn add_catalog_entries(&mut self, items: &[AssetKey]) -> Result<CatalogEdit, ProjectError> {
        let unknown = items.iter().find(|item| {
            item.kind == "expression"
                && !item
                    .character
                    .as_deref()
                    .is_some_and(|id| self.project.characters.iter().any(|c| c.id == id))
        });
        if let Some(item) = unknown {
            return Ok(CatalogEdit::Unsupported {
                message: format!(
                    "{} は設定DBに無いキャラクターなので、差分をカタログに足せません。先にキャラクターを登録してください",
                    item.character.as_deref().unwrap_or("（キャラクターなし）")
                ),
            });
        }
        self.edit_catalog(|text| {
            let mut text = text.to_owned();
            for item in items {
                text = add_entry(&text, &item.kind, item.character.as_deref(), &item.name)?;
            }
            Ok(text)
        })
    }

    /// カタログの意味名に、`assets/` の中のファイルを割り当てる（[`set_file`]）。`file` は選んだファイルの
    /// パス。`assets/` の外のファイルは割り当てない。
    pub fn assign_asset_file(
        &mut self,
        item: &AssetKey,
        file: &Path,
    ) -> Result<CatalogEdit, ProjectError> {
        let Some(relative) = assets_relative(file, &self.root) else {
            return Ok(CatalogEdit::Unsupported {
                message: "作品フォルダの assets/ の中のファイルを選んでください".to_owned(),
            });
        };
        self.edit_catalog(|text| {
            set_file(
                text,
                &item.kind,
                item.character.as_deref(),
                &item.name,
                &relative,
            )
        })
    }

    /// D&D で渡されたファイルを素材へ割り当てる（T5-12、D099）。
    /// `assets/` 内のファイルはそのまま割り当て、`assets/` 外のファイルは種別フォルダへ非破壊コピーしてから割り当てる。
    /// 未登録の意味名も（立ち絵は登録済みキャラであれば）カタログ追加と同時に割り当てる。
    pub fn import_and_assign_asset_file(
        &mut self,
        item: &AssetKey,
        source: &Path,
    ) -> Result<(CatalogEdit, Option<String>), ProjectError> {
        let Ok(meta) = fs::symlink_metadata(source) else {
            return Ok((
                CatalogEdit::Unsupported {
                    message: format!("ファイルが見つかりません：{}", source.display()),
                },
                None,
            ));
        };
        if meta.file_type().is_symlink() {
            return Ok((
                CatalogEdit::Unsupported {
                    message:
                        "シンボリックリンクではなく、実体の画像または音声ファイルをドロップしてください"
                            .to_owned(),
                },
                None,
            ));
        }
        if !meta.is_file() {
            return Ok((
                CatalogEdit::Unsupported {
                    message: "フォルダではなく、画像または音声ファイルをドロップしてください"
                        .to_owned(),
                },
                None,
            ));
        }
        if !crate::assets::is_allowed_asset_extension(&item.kind, source) {
            let expected = match item.kind.as_str() {
                "background" | "expression" => "画像ファイル（png / jpg / webp / gif / avif）",
                "bgm" | "se" => "音声ファイル（ogg / mp3 / wav / m4a / flac / opus）",
                _ => "対応する素材ファイル",
            };
            return Ok((
                CatalogEdit::Unsupported {
                    message: format!("この素材には {expected} をドロップしてください"),
                },
                None,
            ));
        }
        if item.kind == "expression" {
            let registered = item
                .character
                .as_deref()
                .is_some_and(|cid| self.project.characters.iter().any(|c| c.id == cid));
            if !registered {
                return Ok((
                    CatalogEdit::Unsupported {
                        message: "キャラクターが設定DBに未登録のため割り当てできません。先にキャラクターを登録してください"
                            .to_owned(),
                    },
                    None,
                ));
            }
        }

        let (relative, copied_rel, created_path) = if let Some(existing_rel) =
            assets_relative(source, &self.root)
        {
            (existing_rel, None, None)
        } else {
            let catalog_path = self.root.join(crate::assets::CATALOG_FILE);
            if catalog_path.exists() {
                self.ensure_inside_root(&catalog_path)?;
            }
            let catalog_text = self.catalog_text()?.unwrap_or_default();
            let subdir = match crate::assets::target_subdir_for_import(
                &item.kind,
                item.character.as_deref(),
                &catalog_text,
            ) {
                Ok(dir) => dir,
                Err(message) => return Ok((CatalogEdit::Unsupported { message }, None)),
            };
            let (dest_path, newly_created) = match crate::assets::copy_into_assets_non_destructive(
                &self.root, &subdir, source,
            ) {
                Ok(pair) => pair,
                Err(message) => return Ok((CatalogEdit::Unsupported { message }, None)),
            };
            let Some(rel) = assets_relative(&dest_path, &self.root) else {
                if newly_created {
                    let _ = fs::remove_file(&dest_path);
                }
                return Ok((
                    CatalogEdit::Unsupported {
                        message: "コピー先が assets/ の中として確認できませんでした".to_owned(),
                    },
                    None,
                ));
            };
            let created = newly_created.then_some(dest_path);
            (rel.clone(), Some(format!("assets/{rel}")), created)
        };

        let edit_result = self.edit_catalog(|text| {
            match set_file(
                text,
                &item.kind,
                item.character.as_deref(),
                &item.name,
                &relative,
            ) {
                Ok(updated) => Ok(updated),
                Err(CatalogEditError::NotFound(_)) => {
                    let added = add_entry(text, &item.kind, item.character.as_deref(), &item.name)?;
                    set_file(
                        &added,
                        &item.kind,
                        item.character.as_deref(),
                        &item.name,
                        &relative,
                    )
                }
                Err(e) => Err(e),
            }
        });

        match edit_result {
            Ok(edit @ CatalogEdit::Saved { .. }) | Ok(edit @ CatalogEdit::Unchanged) => {
                Ok((edit, copied_rel))
            }
            Ok(edit @ CatalogEdit::Unsupported { .. }) => {
                if let Some(created) = created_path {
                    let _ = fs::remove_file(created);
                }
                Ok((edit, None))
            }
            Err(e) => {
                if let Some(created) = created_path {
                    let _ = fs::remove_file(created);
                }
                Err(e)
            }
        }
    }

    /// フロー図の配置を保存する（[`update_layout`]）。書いた内容を覚え、その監視の通知を無視する
    /// （自分で書いた配置を読み直して、動かしている途中のノードを戻さないため。D048）。
    pub fn update_layout(
        &mut self,
        level: &str,
        positions: &BTreeMap<String, Point>,
        replace: bool,
    ) -> Result<(), LayoutError> {
        let text = update_layout(&self.root, level, positions, replace)?;
        self.layout_written = Some(text);
        Ok(())
    }

    /// `story/` に章（空の `.scn`）を足す。`name` に `.scn` が無ければ補う。`part1/ch01` のように `/` で区切れば、
    /// `story/` の下のフォルダに足す（無ければ作る。T2-10、D061）。足したファイルのパスを返す。
    pub fn add_chapter(&mut self, name: &str) -> Result<String, ProjectError> {
        let name = chapter_name(name).ok_or_else(|| {
            error(
                &self.root.join("story"),
                io::ErrorKind::InvalidInput,
                "章のファイル名は、`.` で始まらない名前を `/` で区切って書きます（`..` は使えません）",
            )
        })?;
        let file = format!("story/{name}");
        let path = self.root.join(&file);
        if self.file(&file).is_some() || path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "同じ名前の章があります",
            ));
        }
        crate::comments::ensure_no_symlink_parents(&self.root, &file)?;
        if let Some(dir) = path.parent() {
            self.ensure_inside_root(dir)?;
            fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
                path: dir.to_owned(),
                source,
            })?;
        }
        crate::comments::ensure_no_symlink_components(&self.root, &file)?;
        if !create_new_file_atomic(&path, "")? {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "同じ名前の章があります",
            ));
        }
        self.insert_file(&file, "");
        Ok(file)
    }

    /// 新規作成した空の章が直前の内容のままであるときだけ安全に削除する（外部書込を誤削除しない）。
    pub fn delete_chapter_if_unchanged(
        &mut self,
        file: &str,
        expected_disk: &str,
    ) -> Result<(), ProjectError> {
        let path = self.root.join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        safe_rollback_remove(&self.root, file, expected_disk).map_err(ProjectError::Refused)?;
        self.remove_file(file);
        self.removed.remove(file);
        Ok(())
    }

    // ---- フロー図からの編集（T2-9、D060） ----

    /// スタブのシーン（見出しと、要約とルートのメタ情報）を、章の `place`（章の末尾・あるシーンの直前・直後。
    /// プロット表示の挿入位置。T4-34）に足す。保存していない変更のある章、まだ取り込んでいない外部の変更のある章には
    /// 足さない。要約はメタ情報の値として読み違えない1行だけ（`ideas::summary_line`）。ルートは1行の値
    /// （`flowedit::meta_value`）で、そうでなければ拒否する。前後の内容は1バイトも変えない。
    pub fn add_stub(
        &mut self,
        file: &str,
        id: &str,
        title: &str,
        summary: Option<&str>,
        route: Option<&str>,
        place: &StubPlace,
    ) -> Result<StoryWritten, ProjectError> {
        let meta = StubMeta {
            summary,
            route,
            ai_draft: false,
        };
        self.add_stub_with(file, id, title, &meta, place)
    }

    /// [`Self::add_stub`] の、メタ情報をまとめて渡す形（AI のカード案から足すときは `status: ai-draft` も。T4-38）。
    pub fn add_stub_with(
        &mut self,
        file: &str,
        id: &str,
        title: &str,
        meta: &StubMeta<'_>,
        place: &StubPlace,
    ) -> Result<StoryWritten, ProjectError> {
        let (at, added) = self.checked_stub(file, id, title, meta, place)?;
        let text = self.insert_scene(file, at, &added)?;
        Ok(StoryWritten {
            file: file.to_owned(),
            text,
        })
    }

    /// スタブを足すときに書き込む行（書かない。足せなければ、足すときと同じ誤り。T4-20、T4-34）。
    pub fn stub_preview(
        &self,
        file: &str,
        id: &str,
        title: &str,
        summary: Option<&str>,
        route: Option<&str>,
        place: &StubPlace,
    ) -> Result<WritePreview, ProjectError> {
        let meta = StubMeta {
            summary,
            route,
            ai_draft: false,
        };
        self.stub_preview_with(file, id, title, &meta, place)
    }

    /// [`Self::stub_preview`] の、メタ情報をまとめて渡す形（T4-38）。
    pub fn stub_preview_with(
        &self,
        file: &str,
        id: &str,
        title: &str,
        meta: &StubMeta<'_>,
        place: &StubPlace,
    ) -> Result<WritePreview, ProjectError> {
        let (at, added) = self.checked_stub(file, id, title, meta, place)?;
        let current = self.text(file).unwrap_or_default();
        Ok(write_preview(file, current, at, &added))
    }

    /// スタブを足せるかを確認し、書き込む位置（バイト位置）と書き込む内容を返す。
    fn checked_stub(
        &self,
        file: &str,
        id: &str,
        title: &str,
        meta: &StubMeta<'_>,
        place: &StubPlace,
    ) -> Result<(usize, String), ProjectError> {
        let StubMeta {
            summary,
            route,
            ai_draft,
        } = *meta;
        let title = self.check_new_scene(file, id, title)?;
        let summary = summary.and_then(summary_line);
        let refused =
            |message: String| error(&self.root.join(file), io::ErrorKind::InvalidInput, &message);
        let route = route
            .map(|r| meta_value(r).map_err(|e| refused(format!("ルート：{e}"))))
            .transpose()?;
        let current = self.text(file).unwrap_or_default();
        let ir = crate::analyze(&self.project);
        let at = match place {
            StubPlace::End => current.len(),
            StubPlace::Before { scene } | StubPlace::After { scene } => {
                let Some((at_file, start, end)) = crate::ai::scene_range(&self.project, &ir, scene)
                else {
                    return Err(refused(format!("シーン {scene} がありません")));
                };
                if at_file != file {
                    return Err(refused(format!(
                        "シーン {scene} は別の章（{at_file}）にあります"
                    )));
                }
                if matches!(place, StubPlace::Before { .. }) {
                    start
                } else {
                    end
                }
            }
        };
        // 開始シーンが変わるなら足さない（動かすのと同じ。R241）：`start_scene` が無い（か、無いシーンを指す）作品では、
        // 本文の最初のシーンが開始シーンなので、それより前に足すと変わる。
        let configured = ir
            .start_scene
            .as_ref()
            .is_some_and(|s| ir.scenes.iter().any(|x| &x.id == s));
        if !configured && let Some(first) = ir.scenes.first() {
            let index = |path: &str| self.project.files.iter().position(|f| f.path == path);
            let earlier = match (index(file), index(&first.file)) {
                (Some(a), Some(b)) => a < b || (a == b && at <= first.span.start),
                _ => false,
            };
            if earlier {
                return Err(refused(format!(
                    "ここに足すと開始シーン（project.toml に start_scene が無いので、最初のシーン {}）が変わるので、足しません。start_scene を書いてから足してください",
                    first.id
                )));
            }
        }
        let added = stub_text(
            current,
            at,
            &title,
            id,
            summary.as_deref(),
            route.as_deref(),
            ai_draft.then_some("ai-draft"),
        );
        Ok((at, added))
    }

    /// シーンのカードの題名と要約を直す（プロット表示。T4-34）。見出しの題名（最後の ` #` の手前まで）と
    /// メタ情報の `summary` の行だけを差し替え、ほかの行は1バイトも変えない。要約が空なら `summary` の行を消す
    /// （メタ情報が空になれば `---` も）。保存していない変更のある章、まだ取り込んでいない外部の変更のある章、
    /// 閉じていないメタ情報（E102）、書いた後に読み直して題名か要約が書いたとおりに読めない（行IDと読み違える
    /// など）か、章の誤り（E）が増えるときは書かない。
    pub fn edit_scene_card(
        &mut self,
        file: &str,
        id: &str,
        title: Option<&str>,
        summary: Option<&str>,
    ) -> Result<StoryWritten, ProjectError> {
        let path = self.root.join(file);
        let refused = |message: &str| error(&path, io::ErrorKind::InvalidInput, message);
        self.check_clean_chapter(file)?;
        let current = self.text(file).unwrap_or_default().to_owned();
        let ir = crate::analyze(&self.project);
        let Some((at_file, start, end)) = crate::ai::scene_range(&self.project, &ir, id) else {
            return Err(refused(&format!("シーン {id} がありません")));
        };
        if at_file != file {
            return Err(refused(&format!(
                "シーン {id} は別の章（{at_file}）にあります"
            )));
        }
        let mut scene = current.get(start..end).unwrap_or_default().to_owned();
        let title = title
            .map(|t| {
                let t = t.trim_matches([' ', '\t']);
                if t.trim_matches('\u{3000}').is_empty() || t.contains(['\n', '\r']) {
                    Err(refused("題名が空か、改行を含んでいます"))
                } else {
                    Ok(t.to_owned())
                }
            })
            .transpose()?;
        if let Some(title) = &title {
            scene = set_heading_title(&scene, title).map_err(|e| refused(&e))?;
        }
        let summary = match summary {
            Some(s) if s.trim_matches([' ', '\t']).is_empty() => {
                scene = remove_meta_line(&scene, "summary").map_err(|e| refused(&e))?;
                Some(None)
            }
            Some(s) => {
                let value = meta_value(s).map_err(|e| refused(&format!("要約：{e}")))?;
                scene =
                    crate::ai::set_meta_line(&scene, "summary", &value).map_err(|e| refused(&e))?;
                Some(Some(value))
            }
            None => None,
        };
        let text = format!(
            "{}{scene}{}",
            current.get(..start).unwrap_or_default(),
            current.get(end..).unwrap_or_default()
        );
        // 読み直して、書いたとおりに読めることを確認する。
        let mut trial = self.project.clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text.clone_from(&text);
        }
        let trial_ir = crate::analyze(&trial);
        let read = trial_ir.scenes.iter().find(|s| s.id == id);
        let same_title = title
            .as_ref()
            .is_none_or(|t| read.is_some_and(|s| &s.title == t));
        let same_summary = summary
            .as_ref()
            .is_none_or(|v| read.is_some_and(|s| s.meta.summary.as_ref() == v.as_ref()));
        if !same_title || !same_summary {
            return Err(refused(
                "書いたとおりに読めない（行IDやメタ情報の書き方と読み違える）ので、書きません",
            ));
        }
        if let Some(reason) = more_errors(&self.project, file, &text) {
            return Err(refused(&reason));
        }
        self.write_chapter(file, &text)?;
        Ok(StoryWritten {
            file: file.to_owned(),
            text,
        })
    }

    /// 辺を足すときに書き込む行（書かない。足せなければ、足すときと同じ誤り。T4-20）。
    pub fn edge_preview(&self, edge: &FlowEdge) -> Result<WritePreview, ProjectError> {
        let insert = self.checked_edge(edge)?;
        let (start, end) = insert.inserted;
        let added = insert.text.get(start..end).unwrap_or_default();
        Ok(write_preview(&insert.file, &insert.text, start, added))
    }

    /// 辺を書き足した後の章。書き足す章に保存していない変更か、まだ取り込んでいない外部の変更があれば拒否する。
    fn checked_edge(&self, edge: &FlowEdge) -> Result<crate::flowedit::FlowInsert, ProjectError> {
        let insert = insert_edge(&self.project, edge).map_err(ProjectError::Refused)?;
        let path = self.root.join(&insert.file);
        if self.is_dirty(&insert.file) || self.pending.contains_key(&insert.file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidInput,
                "この章には保存していない変更があります。保存してから書き足してください",
            ));
        }
        Ok(insert)
    }

    /// フロー図で引いた辺を、本文に書き足す（ジャンプか選択肢。[`crate::flowedit`]）。書き足す章に保存していない
    /// 変更か、まだ取り込んでいない外部の変更があれば拒否する。
    pub fn add_edge(&mut self, edge: &FlowEdge) -> Result<StoryWritten, ProjectError> {
        let insert = self.checked_edge(edge)?;
        let path = self.root.join(&insert.file);
        match read_disk(&path) {
            Disk::Text(on_disk) if self.disk_text(&insert.file) == Some(on_disk.as_str()) => {}
            _ => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "章が外部で変わっています。取り込んでから書き足してください",
                ));
            }
        }
        write_source(&self.root, &insert.file, &insert.text)?;
        self.set_buffer(&insert.file, &insert.text);
        self.synced(&insert.file, &insert.text);
        Ok(StoryWritten {
            file: insert.file,
            text: insert.text,
        })
    }

    // ---- 名前の変更と章の名前の変更・削除（T2-8、D059） ----

    /// 名前を変える（[`crate::rename`]）。置き換える本文のファイルは、保存していない変更ごと書く（変わるファイルを
    /// すべてそろえて書くため）。まだ取り込んでいない外部の変更のある章があれば、何も変えずに拒否する。
    pub fn rename(&mut self, target: &RenameTarget, new: &str) -> Result<Renamed, ProjectError> {
        let plan =
            plan_rename(&self.project, &self.root, target, new).map_err(ProjectError::Refused)?;
        // 書く前に、すべてを確認する（途中で拒否して、一部だけ書かないため）。
        let read_only = |path: &Path| fs::metadata(path).is_ok_and(|m| m.permissions().readonly());
        for change in &plan.story {
            let path = self.root.join(&change.file);
            let same = match read_disk(&path) {
                Disk::Text(text) => self.disk_text(&change.file) == Some(text.as_str()),
                Disk::Missing | Disk::Unreadable => false,
            };
            if self.pending.contains_key(&change.file) || !same {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "外部で変わっています。取り込んでから名前を変えてください",
                ));
            }
            if read_only(&path) {
                return Err(error(
                    &path,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルです",
                ));
            }
        }
        let moved_to: BTreeSet<&str> = plan.moves.iter().map(|m| m.to.as_str()).collect();
        for m in &plan.moves {
            let (from, to) = (self.root.join(&m.from), self.root.join(&m.to));
            if !from.exists() || to.exists() {
                return Err(error(
                    &to,
                    io::ErrorKind::AlreadyExists,
                    "ファイルの名前を変えられません",
                ));
            }
            if read_only(&from) {
                return Err(error(
                    &from,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルです",
                ));
            }
        }
        for change in &plan.settings {
            let path = self.root.join(&change.file);
            if !moved_to.contains(change.file.as_str()) && read_only(&path) {
                return Err(error(
                    &path,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルです",
                ));
            }
        }
        let mut done = Renamed {
            story: Vec::new(),
            settings: Vec::new(),
            story_edits: plan.story_edits,
            notes: plan.notes.clone(),
            problem: None,
            provenance: Vec::new(),
        };
        let result = self.write_rename(&plan, &mut done);
        if !plan.settings.is_empty() || !plan.moves.is_empty() {
            let _ = self.reload_settings();
        }
        if let Err(e) = result {
            done.problem = Some(e.to_string());
        }
        Ok(done)
    }

    /// 名前の変更を書く（本文、ファイル名、設定、フロー図の位置の順）。書いたものを `done` に入れる。
    fn write_rename(
        &mut self,
        plan: &crate::rename::RenamePlan,
        done: &mut Renamed,
    ) -> Result<(), ProjectError> {
        for change in &plan.story {
            // 保存していない変更ごと書くので、名前を置き換える前の本文で、人が直した AI の行を記録する
            // （名前の置き換えそのものは数えない。本文を書けてから記録する。T3-4、D065）。
            let before = self.base.get(&change.file).cloned();
            let current = self.text(&change.file).map(str::to_owned);
            let external = self.disk.get(&change.file).cloned().flatten();
            write_source(&self.root, &change.file, &change.text)?;
            if let (Some(before), Some(current)) = (before, current)
                && before != current
            {
                let (ids, problem) =
                    self.record_edited_ai_lines(&before, external.as_deref(), &current);
                done.provenance.extend(ids);
                if let Some(problem) = problem {
                    done.notes
                        .push(format!("出自の記録を書けませんでした：{problem}"));
                }
            }
            self.set_buffer(&change.file, &change.text);
            self.synced(&change.file, &change.text);
            done.story.push(StoryWritten {
                file: change.file.clone(),
                text: change.text.clone(),
            });
        }
        for m in &plan.moves {
            let (from, to) = (self.root.join(&m.from), self.root.join(&m.to));
            fs::rename(&from, &to).map_err(|source| ProjectError::Write { path: to, source })?;
            self.moved_away.insert(m.from.clone());
            // 項目の出自を新しいパスへコピーする（移り先に残っていた古い記録は打ち消す。T4-3）。
            if is_field_file(&m.from) {
                let moved = read_provenance(&self.root).and_then(|provenance| {
                    let mut records = reset_field_records(&provenance, &m.to, &provenance_now());
                    records.extend(moved_field_records(&provenance, &m.from, &m.to));
                    append_provenance(&self.root, &records)
                });
                if let Err(e) = moved {
                    done.notes
                        .push(format!("出自の記録を書けませんでした：{e}"));
                }
            }
        }
        for change in &plan.settings {
            write_source(&self.root, &change.file, &change.text)?;
            self.settings_written
                .insert(change.file.clone(), change.text.clone());
            done.settings.push(change.file.clone());
        }
        if let Some(layout) = &plan.layout
            && let Ok(Some(text)) =
                rename_layout_key(&self.root, &layout.level, &layout.from, &layout.to)
        {
            self.layout_written = Some(text);
        }
        Ok(())
    }

    /// 章のファイル名を変える（`story/` の中で）。保存していない変更はそのまま持ち越す。`layout.json` の章の
    /// 位置も移す。変えた後のパスを返す。
    pub fn rename_chapter(&mut self, file: &str, name: &str) -> Result<String, ProjectError> {
        let path = self.root.join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        if self.pending.contains_key(file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidData,
                "外部で変わっています。取り込んでから名前を変えてください",
            ));
        }
        // 同じフォルダの中で名前を変える。
        let name = chapter_name(name)
            .filter(|n| !n.contains('/'))
            .ok_or_else(|| {
                error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "章のファイル名は、フォルダを含まない名前で書きます",
                )
            })?;
        let dir = file.rsplit_once('/').map_or("story", |(dir, _)| dir);
        let to = format!("{dir}/{name}");
        if to == file {
            return Ok(to);
        }
        let to_path = self.root.join(&to);
        if self.file(&to).is_some() || to_path.exists() {
            return Err(error(
                &to_path,
                io::ErrorKind::AlreadyExists,
                "同じ名前の章があります",
            ));
        }
        fs::rename(&path, &to_path).map_err(|source| ProjectError::Write {
            path: to_path.clone(),
            source,
        })?;
        if let Some(source) = self.project.files.iter_mut().find(|f| f.path == file) {
            to.clone_into(&mut source.path);
        }
        self.project.files.sort_by(|a, b| a.path.cmp(&b.path));
        if let Some(disk) = self.disk.remove(file) {
            self.disk.insert(to.clone(), disk);
        }
        if let Some(base) = self.base.remove(file) {
            self.base.insert(to.clone(), base);
        }
        if let Ok(Some(text)) = rename_layout_key(&self.root, "chapter", file, &to) {
            self.layout_written = Some(text);
        }
        Ok(to)
    }

    /// 章を消す（ファイルを消し、閉じる）。開いている章だけ。
    pub fn delete_chapter(&mut self, file: &str) -> Result<(), ProjectError> {
        let path = self.root.join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(ProjectError::Write { path, source }),
        }
        self.remove_file(file);
        self.removed.remove(file);
        Ok(())
    }

    // ---- 外部の変更とのマージ（T2-7、D058） ----

    /// マージの元・自分・外部。自分は今の本文。外部は、選ぶ前の外部の内容があればそれ、無ければディスクの内容。元は、
    /// アプリが渡したもの（通知の途中の競合で、アプリが読み込み直す前の内容を覚えているとき）か、選ぶ前の外の
    /// 内容があればディスクの内容（読み込んだときの内容）。外部で消されたファイルはマージしない。
    fn merge_inputs(
        &self,
        file: &str,
        base: Option<&str>,
    ) -> Result<(String, String, String), ProjectError> {
        let path = self.root.join(file);
        let invalid = |message: &str| error(&path, io::ErrorKind::InvalidInput, message);
        let Some(mine) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let (theirs, known) = match self.pending.get(file) {
            Some(None) => return Err(invalid("外部で消されたファイルは、マージできません")),
            Some(Some(theirs)) => (theirs.clone(), self.disk_text(file).map(str::to_owned)),
            None => match self.disk_text(file) {
                Some(theirs) => (theirs.to_owned(), None),
                None => return Err(invalid("外部で消されたファイルは、マージできません")),
            },
        };
        let Some(base) = base.map(str::to_owned).or(known) else {
            return Err(invalid(
                "マージの元が分からないので、マージできません。読み込み直すか、自分の変更を残してください",
            ));
        };
        Ok((base, mine, theirs))
    }

    /// 外部の変更とのマージの結果（3方向。行IDのある行は行IDで対応させる）。画面は競合を並べて選ばせる。
    /// `base` は、アプリが覚えている元（通知の途中の競合のとき）。
    pub fn merge_view(&self, file: &str, base: Option<&str>) -> Result<Merge, ProjectError> {
        let (base, mine, theirs) = self.merge_inputs(file, base)?;
        Ok(merge_scn(&base, &mine, &theirs))
    }

    /// マージを適用する：競合ごとに選んだ結果を、保存していない変更として開く（ディスクの内容は外部の内容。
    /// 「自分の変更を残す」と同じ扱い）。`token` は画面に見せたマージの [`Merge::token`] で、今の入力から作った
    /// マージと違えば（見せた後に本文か外部の内容が変わった）、何も変えずに拒否する。
    pub fn apply_merge(
        &mut self,
        file: &str,
        base: Option<&str>,
        choices: &[Choice],
        token: &str,
    ) -> Result<MergeApplied, ProjectError> {
        // アプリが覚えていた元（通知の途中の競合）は、人が直し始めた元でもある（出自の記録。T3-4）。
        let given = base.map(str::to_owned);
        let (base, mine, theirs) = self.merge_inputs(file, base)?;
        let merge = merge_scn(&base, &mine, &theirs);
        let refuse = |message: &str| {
            Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                message,
            ))
        };
        if merge.token != token {
            return refuse(
                "マージを開いた後に、本文か外部の内容が変わりました。もう一度マージしてください",
            );
        }
        let Some(text) = merge.resolve(choices) else {
            return refuse("選んだ数が、競合の数と合いません。もう一度マージしてください");
        };
        if let Some(given) = &given {
            self.remember_base(file, given);
        }
        let disk = self.keep_mine(file, &text)?;
        Ok(MergeApplied { text, disk })
    }

    // ---- 企画とアイデアメモ（T2-6、D057） ----

    /// 企画書（`concept.md`）を、ひな形（`scn new` と同じ）で作る。もうあれば作らない。書いた内容を返す。
    pub fn create_concept(&mut self) -> Result<String, ProjectError> {
        let path = self.root.join(CONCEPT_FILE);
        if path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "企画書（concept.md）はもうあります",
            ));
        }
        let text = CONCEPT_TEMPLATE.to_owned();
        self.write_settings_file(CONCEPT_FILE, &text)?;
        self.reset_stale_fields(CONCEPT_FILE);
        Ok(text)
    }

    /// アイデアメモを新しく作る：`ideas/idea-NNN.md`（使われていない最初の番号）に、`status: 未整理` と
    /// タグと本文を書く。書いたパスと内容を返す。
    pub fn create_idea(
        &mut self,
        body: &str,
        tags: &[String],
    ) -> Result<(String, String), ProjectError> {
        self.create_idea_as(body, tags, UNSORTED)
    }

    /// [`Self::create_idea`] の、状態を決めて作る形（プロット表示のネタ出しは採用。T4-38）。
    fn create_idea_as(
        &mut self,
        body: &str,
        tags: &[String],
        status: &str,
    ) -> Result<(String, String), ProjectError> {
        self.create_idea_with_created(body, tags, status, None)
    }

    /// 状態と任意の `created` タイムスタンプを指定してアイデアメモを作成する（設定スナップショット用。T5-11）。
    fn create_idea_with_created(
        &mut self,
        body: &str,
        tags: &[String],
        status: &str,
        created: Option<&str>,
    ) -> Result<(String, String), ProjectError> {
        let dir = self.root.join(IDEAS_DIR);
        if body.trim().is_empty() {
            return Err(error(
                &dir,
                io::ErrorKind::InvalidInput,
                "メモの本文が空です",
            ));
        }
        let tags: Vec<String> = tags
            .iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        let text = new_idea_text(body, &tags)
            .and_then(|t| {
                if status == UNSORTED {
                    Ok(t)
                } else {
                    set_field(&t, "status", &serde_json::Value::String(status.to_owned()))
                }
            })
            .and_then(|t| match created {
                Some(stamp) => {
                    set_field(&t, "created", &serde_json::Value::String(stamp.to_owned()))
                }
                None => Ok(t),
            })
            .map_err(|e| error(&dir, io::ErrorKind::InvalidInput, &e.to_string()))?;
        self.ensure_inside_root(&dir)?;
        fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
            path: dir.clone(),
            source,
        })?;
        self.ensure_inside_root(&dir)?;
        let initial = new_idea_file(&self.root);
        let start_num: usize = initial
            .strip_prefix("ideas/idea-")
            .and_then(|s| s.strip_suffix(".md"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut chosen: Option<String> = None;
        for offset in 0..10_000usize {
            let file = format!("{IDEAS_DIR}/idea-{:03}.md", start_num + offset);
            let full = self.root.join(&file);
            self.ensure_inside_root(&full)?;
            match OpenOptions::new().write(true).create_new(true).open(&full) {
                Ok(mut f) => {
                    f.write_all(text.as_bytes())
                        .and_then(|()| f.sync_all())
                        .map_err(|source| ProjectError::Write {
                            path: full.clone(),
                            source,
                        })?;
                    chosen = Some(file);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(ProjectError::Write { path: full, source });
                }
            }
        }
        let file = chosen.ok_or_else(|| {
            error(
                &dir,
                io::ErrorKind::AlreadyExists,
                "アイデアメモの新しいファイル名を確保できませんでした",
            )
        })?;
        self.settings_written.insert(file.clone(), text.clone());
        // 前に同じ名前のメモが AI のものだった記録が残っていれば打ち消す（T4-29）。
        self.reset_stale_fields(&file);
        Ok((file, text))
    }

    /// 組み込みのタスクの定義（`ai/<タスク>.yaml`）を、ひな形から作品フォルダに足す（T4-29。前に作った作品で、
    /// 新しく足したタスクを使えるように）。もうあるときと、ひな形の無いタスクは拒否する。足したパス。
    pub fn add_task_template(&mut self, task: &str) -> Result<String, ProjectError> {
        let file = format!("ai/{task}.yaml");
        let path = self.root.join(&file);
        let Some(text) = crate::scaffold::task_template(task) else {
            return Err(error(
                &path,
                io::ErrorKind::NotFound,
                "組み込みのタスクではありません",
            ));
        };
        if path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "タスクの定義はもうあります",
            ));
        }
        fs::create_dir_all(self.root.join("ai")).map_err(|source| ProjectError::Write {
            path: self.root.join("ai"),
            source,
        })?;
        self.write_settings_file(&file, text)?;
        Ok(file)
    }

    /// ネタ出しの候補のうち人が選んだものを、順にアイデアメモ（未整理。プロット表示から足すときは `adopted` で
    /// 採用にし、未配置に出す。T4-38）として足し、本文の出自を `ai` と記録する（T4-29、D088）。足したメモのパスと内容と、途中で足せなかった理由（足せなかったところで止める。追加した項目は
    /// 残すので、画面に出して二重に足さないようにする）。出自を書けなかった理由は
    /// [`Self::take_field_provenance_problem`] で受け取れる。
    pub fn add_ai_ideas(
        &mut self,
        candidates: &[crate::ai::IdeaCandidate],
        task: &str,
        model: &str,
        adopted: bool,
    ) -> (Vec<(String, String)>, Option<String>) {
        let status = if adopted { ADOPTED } else { UNSORTED };
        let mut added = Vec::new();
        let mut problem = None;
        for candidate in candidates {
            let made = self.create_idea_as(&candidate.memo_body(), &candidate.tags, status);
            let (file, text) = match made {
                Ok(made) => made,
                Err(e) => {
                    let failed = Some(format!(
                        "{}件目のメモを足せませんでした（それより前の{}件は足しました）：{e}",
                        added.len() + 1,
                        added.len()
                    ));
                    if problem.is_some() {
                        self.field_provenance_problem = problem;
                    }
                    return (added, failed);
                }
            };
            if let Err(e) = self.record_ai_fields(
                &file,
                &[crate::provenance::BODY_KEY.to_owned()],
                task,
                model,
            ) {
                problem.get_or_insert(e);
            }
            added.push((file, text));
        }
        if problem.is_some() {
            self.field_provenance_problem = problem;
        }
        (added, None)
    }

    /// アイデアメモを昇格する：昇格先（設定DBのエントリ、章の末尾のスタブのシーン）を作り、メモに
    /// `status: 採用` と `promoted_to` を書く（直したキーの行だけを差し替える）。`seen` はアプリが知っている
    /// メモの内容で、今の内容と違えば何も作らない。昇格先を作れないとき（使われているID、保存していない変更の
    /// ある章など）はエラーで、メモも変えない。
    pub fn promote_idea(
        &mut self,
        file: &str,
        seen: &str,
        promotion: &Promotion,
    ) -> Result<Promoted, ProjectError> {
        let path = self.root.join(file);
        if !is_idea_path(file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidInput,
                "アイデアメモ（ideas/*.md）のパスではありません",
            ));
        }
        let current = self.read_settings_file(&path)?;
        if current != seen {
            return Ok(Promoted::Conflict { text: current });
        }
        let target = promotion.promoted_to();
        let text = match set_field(&current, "status", &serde_json::Value::from(ADOPTED))
            .and_then(|t| set_field(&t, "promoted_to", &serde_json::Value::from(target.clone())))
        {
            Ok(text) => text,
            Err(e) => {
                return Ok(Promoted::Unsupported {
                    message: e.to_string(),
                });
            }
        };
        // メモに書けなければ（読み取り専用）、昇格先を作る前に拒否する。
        if fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &path,
                io::ErrorKind::PermissionDenied,
                "メモが読み取り専用なので、昇格できません",
            ));
        }
        // 本文の改行は、作るファイルの改行（`\n`）にそろえる。
        let body = body_of(&current).replace("\r\n", "\n");
        let scene = match promotion {
            Promotion::Entry { type_id, id, name } => {
                // 伏線の型の定義が無ければ標準の定義を作る。ファイルはあるのに読めなければ（YAML の誤りなど）、
                // 人の書いた定義を上書きしないように拒否する。
                let type_file = self
                    .root
                    .join(format!("bible/types/{FORESHADOW_TYPE}.yaml"));
                let defined = self.project.bible.types.iter().any(|t| t.id == *type_id);
                if type_id == FORESHADOW_TYPE && !defined && type_file.exists() {
                    return Err(error(
                        &type_file,
                        io::ErrorKind::InvalidData,
                        "伏線の型の定義を読めません。直してから昇格してください",
                    ));
                }
                let type_missing = type_id == FORESHADOW_TYPE && !defined;
                self.check_new_entry(type_id, id, name, type_missing)?;
                if type_missing {
                    let types = self.root.join("bible/types");
                    fs::create_dir_all(&types).map_err(|source| ProjectError::Write {
                        path: types,
                        source,
                    })?;
                    self.write_settings_file(
                        &format!("bible/types/{FORESHADOW_TYPE}.yaml"),
                        FORESHADOW_TYPE_TEXT,
                    )?;
                }
                self.create_entry_with_body(type_id, id, name, &body)?;
                None
            }
            Promotion::Scene {
                file: chapter,
                id,
                title,
                place,
                route,
            } => {
                // 書く位置とルート（プロット表示の未配置から挿入位置へ置いたとき。T4-36）。要約はメモの最初の行。
                let meta = StubMeta {
                    summary: Some(&body),
                    route: route.as_deref(),
                    ai_draft: false,
                };
                let (at, added) = self.checked_stub(chapter, id, title, &meta, place)?;
                let text = self.insert_scene(chapter, at, &added)?;
                Some(StoryWritten {
                    file: chapter.clone(),
                    text,
                })
            }
        };
        // 昇格先はもう作ったので、メモを書けなくてもエラーにはせず、作ったものを返す（アプリの画面とコアの
        // 内容を食い違わせない）。
        if let Err(e) = self.write_settings_file(file, &text) {
            return Ok(Promoted::MemoUnwritten {
                target,
                scene,
                message: e.to_string(),
            });
        }
        Ok(Promoted::Saved {
            text,
            target,
            scene,
        })
    }

    /// スタブのシーンを足せるかを確認し、題名（前後の空白を除いたもの）を返す。章は開いている本文のファイルで、
    /// 保存していない変更も、まだ取り込んでいない外部の変更も無いこと。シーンIDは形が正しく、使われていないこと。
    fn check_new_scene(&self, file: &str, id: &str, title: &str) -> Result<String, ProjectError> {
        let path = self.root.join(file);
        let invalid = |message: &str| error(&path, io::ErrorKind::InvalidInput, message);
        self.check_clean_chapter(file)?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(invalid("シーンIDは英数字と _ で書きます"));
        }
        if crate::analyze(&self.project)
            .scenes
            .iter()
            .any(|s| s.id == id)
        {
            return Err(invalid(&format!("シーンID {id} はもう使われています")));
        }
        let title = title.trim();
        if title.is_empty() || title.contains(['\n', '\r']) {
            return Err(invalid("題名が空か、改行を含んでいます"));
        }
        Ok(title.to_owned())
    }

    // ---- あらすじ（`plot/`。T4-36、D092） ----

    /// 作品のあらすじ（読み飛ばしたものの通知も）。
    pub fn synopses(&self) -> Synopses {
        read_synopses(&self.root)
    }

    /// あらすじの本文を書く（T4-36）。`file` があれば、そのファイルの本文だけを差し替える（フロントマターは
    /// 1バイトも変えない）。`seen` は画面が読んだときの内容で、ディスクの内容と違えば書かずに今の内容を返す。
    /// `file` が無ければ、ルート `route`（`None` はルートの無い列）のあらすじを新しく作る（そのルートのあらすじが
    /// もうあれば拒否する）。今の出自が `ai` の本文を人が直したら `ai-edited` と記録する。
    pub fn write_synopsis(
        &mut self,
        file: Option<&str>,
        route: Option<&str>,
        seen: Option<&str>,
        body: &str,
    ) -> Result<SynopsisWritten, ProjectError> {
        self.write_synopsis_as(file, route, seen, body, None)
    }

    /// あらすじの本文を書く。`ai` が `Some((タスク, モデル))` なら AI が書いたものとして本文の出自を `ai` と記録し、
    /// `None` なら人が書いたものとして、今の出自が `ai` の本文を直したら `ai-edited` と記録する。
    fn write_synopsis_as(
        &mut self,
        file: Option<&str>,
        route: Option<&str>,
        seen: Option<&str>,
        body: &str,
        ai: Option<(&str, &str)>,
    ) -> Result<SynopsisWritten, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let body = body.replace("\r\n", "\n");
        let Some(file) = file else {
            let route = route
                .map(|r| meta_value(r).map_err(|e| refused(format!("ルート：{e}"))))
                .transpose()?;
            if let Some(existing) = self.synopses().for_route(route.as_deref()) {
                return Err(refused(format!(
                    "このルートのあらすじは {} にあります",
                    existing.file
                )));
            }
            let dir = self.root.join(PLOT_DIR);
            fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
                path: dir.clone(),
                source,
            })?;
            let file = new_synopsis_file(&self.root, route.as_deref());
            let text = new_synopsis_text(route.as_deref(), &body);
            if let Some((task, model)) = ai {
                let prov_path = self.root.join(PROVENANCE_FILE);
                self.ensure_inside_root(&prov_path)?;
                if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                    return Err(error(
                        &prov_path,
                        io::ErrorKind::PermissionDenied,
                        "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                    ));
                }
                let prov = read_provenance(&self.root)?;
                if !prov.problems.is_empty() {
                    return Err(error(
                        &prov_path,
                        io::ErrorKind::InvalidData,
                        "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                    ));
                }
                self.write_settings_file(&file, &text)?;
                let at = provenance_now();
                let mut records = reset_field_records(&prov, &file, &at);
                records.push(Record {
                    file: Some(file.clone()),
                    key: Some(crate::provenance::BODY_KEY.to_owned()),
                    origin: AI.to_owned(),
                    task: task.to_owned(),
                    model: model.to_owned(),
                    at,
                    ..Record::default()
                });
                if let Err(e) = append_provenance(&self.root, &records) {
                    let _ = fs::remove_file(self.root.join(&file));
                    self.settings_written.remove(&file);
                    return Err(e);
                }
            } else {
                self.write_settings_file(&file, &text)?;
                // 前に同じ名前のあらすじが AI のものだった記録が残っていれば打ち消す。
                self.reset_stale_fields(&file);
            }
            let prior_provenance = ai.map(|_| PriorFieldProvenance {
                file: file.clone(),
                key: crate::provenance::BODY_KEY.to_owned(),
                ..PriorFieldProvenance::default()
            });
            return Ok(SynopsisWritten::Saved {
                file,
                before: None,
                text,
                prior_provenance,
            });
        };
        if !is_plot_path(file) {
            return Err(refused(format!(
                "{file} はあらすじ（plot/*.md）のパスではありません"
            )));
        }
        let current = match read_disk(&self.root.join(file)) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(refused(format!("{file} はUTF-8で読めないので、書きません")));
            }
        };
        let Some(current) = current.filter(|c| Some(c.as_str()) == seen) else {
            return Ok(SynopsisWritten::Conflict {
                file: file.to_owned(),
                text: match read_disk(&self.root.join(file)) {
                    Disk::Text(text) => Some(text),
                    _ => None,
                },
            });
        };
        // フロントマターの無いあらすじに `---` で始まる本文を書くと、フロントマターと読み違えるので、空の
        // フロントマターを置く。
        let has_front = body_of(&current).len() != current.trim_start_matches('\u{feff}').len();
        let text = if !has_front && body.starts_with("---") {
            new_synopsis_text(None, &body)
        } else {
            set_body(&current, &body)
        };
        let (prior_provenance, prov_for_ai) = if let Some((task, model)) = ai {
            let prov_path = self.root.join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                ));
            }
            let prov = read_provenance(&self.root)?;
            if !prov.problems.is_empty() {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::InvalidData,
                    "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                ));
            }
            let prior = prov
                .latest_fields()
                .get(&(file, crate::provenance::BODY_KEY))
                .map(|rec| PriorFieldProvenance {
                    file: file.to_owned(),
                    key: crate::provenance::BODY_KEY.to_owned(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                })
                .unwrap_or_else(|| PriorFieldProvenance {
                    file: file.to_owned(),
                    key: crate::provenance::BODY_KEY.to_owned(),
                    ..PriorFieldProvenance::default()
                });
            (Some(prior), Some((task, model)))
        } else {
            (None, None)
        };
        self.write_settings_file(file, &text)?;
        if let Some((task, model)) = prov_for_ai {
            let record = Record {
                file: Some(file.to_owned()),
                key: Some(crate::provenance::BODY_KEY.to_owned()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: provenance_now(),
                ..Record::default()
            };
            if let Err(e) = append_provenance(&self.root, &[record]) {
                if let Err(rb_err) = write_source(&self.root, file, &current) {
                    return Err(refused(format!(
                        "出自の記録に失敗しました（{e}）。さらにあらすじの巻き戻しにも失敗しました：{rb_err}"
                    )));
                }
                self.settings_written.insert(file.to_owned(), current);
                return Err(e);
            }
        } else {
            self.record_edited_ai_fields(file, &current, &text);
        }
        Ok(SynopsisWritten::Saved {
            file: file.to_owned(),
            before: Some(current),
            text,
            prior_provenance,
        })
    }

    /// あらすじの下書き（AI の応答。T4-37）：そのルートのあらすじが無いか本文が空なら書き（`propose_only` なら
    /// 書かない）、出自を `ai` と記録する。本文があれば書かずに、今の本文と案を返す（人が採用する）。
    pub fn write_plot_draft(
        &mut self,
        route: Option<&str>,
        body: &str,
        propose_only: bool,
        task: &str,
        model: &str,
    ) -> Result<PlotDraft, ProjectError> {
        let existing = self.synopses().for_route(route).cloned();
        let empty = existing.as_ref().is_none_or(|s| s.body.trim().is_empty());
        if propose_only || !empty {
            return Ok(PlotDraft::Proposed {
                file: existing.as_ref().map(|s| s.file.clone()),
                route: route.map(str::to_owned),
                current: existing
                    .as_ref()
                    .map(|s| s.body.clone())
                    .unwrap_or_default(),
                proposed: body.to_owned(),
                seen: existing.map(|s| s.text),
            });
        }
        let written = match &existing {
            Some(s) => self.write_synopsis_as(
                Some(&s.file),
                None,
                Some(&s.text),
                body,
                Some((task, model)),
            )?,
            None => self.write_synopsis_as(None, route, None, body, Some((task, model)))?,
        };
        match written {
            SynopsisWritten::Saved {
                file,
                before,
                text,
                prior_provenance,
            } => Ok(PlotDraft::Written {
                file,
                before,
                text,
                prior_provenance,
            }),
            SynopsisWritten::Conflict { file, .. } => Err(ProjectError::Refused(format!(
                "{file} が外部で変わったので、書きませんでした。もう一度実行してください"
            ))),
        }
    }

    /// あらすじの案を採用する（人の操作。T4-37）：あらすじの本文を案で置き換え（無ければ作り）、出自を `ai` と
    /// 記録する。`seen` は案を見せたときの内容で、今のディスクの内容と違えば書かずに今の内容を返す。
    pub fn adopt_plot_draft(
        &mut self,
        route: Option<&str>,
        file: Option<&str>,
        seen: Option<&str>,
        body: &str,
        task: &str,
        model: &str,
    ) -> Result<SynopsisWritten, ProjectError> {
        self.write_synopsis_as(file, route, seen, body, Some((task, model)))
    }

    // ---- 動かす・消す・取り消す（プロット表示。T4-35、D092） ----

    /// 1つだけあるシーンの範囲（章、見出しの始まり、次の見出しの手前）。無い・IDが重なっているなら拒否する。
    fn single_scene(
        &self,
        ir: &crate::ir::Ir,
        id: &str,
    ) -> Result<(String, usize, usize), ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        match ir.scenes.iter().filter(|s| s.id == id).count() {
            0 => return Err(refused(format!("シーン {id} がありません"))),
            1 => {}
            _ => {
                return Err(refused(format!(
                    "シーンID {id} が重なっています（E108）。本文で直してから動かしてください"
                )));
            }
        }
        crate::ai::scene_range(&self.project, ir, id)
            .ok_or_else(|| refused(format!("シーン {id} がありません")))
    }

    /// シーン `id` のブロックを、章 `file` の `place` へ動かす内容（書かない）。`route` が `Some` ならルートの行も直す
    /// （`Some(None)` は消す）。前後の行は1バイトも変えず、ブロックの後ろの空行と改行だけを行き先にそろえる。動かした
    /// 後に読み直して、辺が変わらないこと、章の誤りが増えないことを確認する。
    fn planned_move(
        &self,
        id: &str,
        file: &str,
        place: &StubPlace,
        route: Option<Option<&str>>,
    ) -> Result<PlannedMove, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let ir = crate::analyze(&self.project);
        let (source, start, end) = self.single_scene(&ir, id)?;
        self.check_clean_chapter(&source)?;
        self.check_clean_chapter(file)?;
        let at = match place {
            StubPlace::End => self.text(file).unwrap_or_default().len(),
            StubPlace::Before { scene } | StubPlace::After { scene } => {
                if scene == id {
                    return Err(refused("動かすシーンの前後には置けません".to_owned()));
                }
                let Some((at_file, s, e)) = crate::ai::scene_range(&self.project, &ir, scene)
                else {
                    return Err(refused(format!("シーン {scene} がありません")));
                };
                if at_file != file {
                    return Err(refused(format!(
                        "シーン {scene} は別の章（{at_file}）にあります"
                    )));
                }
                if matches!(place, StubPlace::Before { .. }) {
                    s
                } else {
                    e
                }
            }
        };
        if source == file && (at == start || at == end) {
            return Err(refused("同じ位置です".to_owned()));
        }
        let source_text = self.text(&source).unwrap_or_default().to_owned();
        let block = source_text.get(start..end).unwrap_or_default();
        let removed_text = without_block(&source_text, start, end);
        let (target_text, at) = if source == file {
            let at = if at >= end { at - (end - start) } else { at };
            (removed_text.clone(), at.min(removed_text.len()))
        } else {
            (self.text(file).unwrap_or_default().to_owned(), at)
        };
        let mut moved = moved_block(block, chapter_newline(&target_text));
        let current_route = ir
            .scenes
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.meta.route.clone());
        let mut route_change = None;
        if let Some(to) = route {
            let to = to
                .map(|r| meta_value(r).map_err(|e| refused(format!("ルート：{e}"))))
                .transpose()?;
            if to != current_route {
                moved = match &to {
                    Some(r) => crate::ai::set_meta_line(&moved, "route", r),
                    None => remove_meta_line(&moved, "route"),
                }
                .map_err(refused)?;
                route_change = Some(RouteChange {
                    from: current_route.clone(),
                    to: to.clone(),
                });
            }
        }
        let added = placed_block(&target_text, at, &moved);
        let new_target = format!(
            "{}{added}{}",
            target_text.get(..at).unwrap_or_default(),
            target_text.get(at..).unwrap_or_default()
        );
        let removed_preview = write_preview(&source, &source_text, start, block);
        let inserted_preview = write_preview(file, &target_text, at, &added);
        let mut texts = vec![(file.to_owned(), new_target)];
        if source != file {
            texts.push((source.clone(), removed_text));
        }
        // 読み直して確認する：辺が変わらない、シーンが行き先に1つ、ルート、章の誤りが増えない。
        let mut trial = self.project.clone();
        for (path, text) in &texts {
            if let Some(f) = trial.files.iter_mut().find(|f| &f.path == path) {
                f.text.clone_from(text);
            }
        }
        let trial_ir = crate::analyze(&trial);
        let edge_list = |ir: &crate::ir::Ir| {
            let mut list: Vec<_> = ir
                .edges
                .iter()
                .map(|e| {
                    (
                        e.from.clone(),
                        e.to.clone(),
                        e.kind,
                        e.via,
                        e.label.clone(),
                        e.cond_text.clone(),
                    )
                })
                .collect();
            list.sort();
            list
        };
        if effective_start(&trial_ir) != effective_start(&ir) {
            return Err(refused(
                "動かすと開始シーン（project.toml に start_scene が無いので、最初のシーン）が変わるので、動かしません。start_scene を書いてから動かしてください"
                    .to_owned(),
            ));
        }
        let moved_scene: Vec<_> = trial_ir.scenes.iter().filter(|s| s.id == id).collect();
        let route_ok = route_change
            .as_ref()
            .is_none_or(|c| moved_scene.first().is_some_and(|s| s.meta.route == c.to));
        if edge_list(&trial_ir) != edge_list(&ir)
            || moved_scene.len() != 1
            || moved_scene.first().is_none_or(|s| s.file != file)
            || !route_ok
        {
            return Err(refused(
                "動かすと本文の読み方が変わるので、動かしません（本文で直してください）".to_owned(),
            ));
        }
        // 誤り（E）が増えないこと（動かす章をどちらも差し替えた後の、それらの章の合計で数える。ブロックの誤りはブロックと
        // 一緒に移るだけなので、章ごとには比べない）。
        let errors = |ir: &crate::ir::Ir| {
            ir.diagnostics
                .iter()
                .filter(|d| texts.iter().any(|(p, _)| *p == d.file) && d.code.starts_with('E'))
                .count()
        };
        if errors(&trial_ir) > errors(&ir) {
            return Err(refused(
                "動かすと章の誤り（E）が増えるので、動かしません".to_owned(),
            ));
        }
        Ok(PlannedMove {
            texts,
            preview: MovePreview {
                removed: removed_preview,
                inserted: inserted_preview,
                route: route_change,
            },
        })
    }

    /// シーンを動かすときに見せるもの（書かない。動かせなければ、動かすときと同じ誤り。T4-35）。
    pub fn move_scene_preview(
        &self,
        id: &str,
        file: &str,
        place: &StubPlace,
        route: Option<Option<&str>>,
    ) -> Result<MovePreview, ProjectError> {
        Ok(self.planned_move(id, file, place, route)?.preview)
    }

    /// シーンのブロック（見出しから次の見出しの手前まで）を、章 `file` の `place` へ動かす（プロット表示。T4-35）。章を
    /// またいでもよく、`route` が `Some` ならルートの行も直す。暗黙に次へ進まない（D017）ので、辺は変わらない。
    /// 別のルートへ動かしたら、フロー図の位置を除く（自動の配置に任せる。R235）。
    pub fn move_scene(
        &mut self,
        id: &str,
        file: &str,
        place: &StubPlace,
        route: Option<Option<&str>>,
    ) -> Result<PlotEdited, ProjectError> {
        let plan = self.planned_move(id, file, place, route)?;
        let rerouted = plan.preview.route.is_some();
        let changes = self.write_chapters(&plan.texts)?;
        let layout_removed = if rerouted {
            self.remove_layout_position("scene", id)
        } else {
            None
        };
        Ok(PlotEdited {
            written: plan
                .texts
                .into_iter()
                .map(|(file, text)| StoryWritten { file, text })
                .collect(),
            changes,
            layout_removed,
            memo: None,
        })
    }

    /// 章をまとめて書く：先にすべての章のディスクの内容が知っている内容と同じかを確認してから書く。前と後を返す。
    fn write_chapters(
        &mut self,
        texts: &[(String, String)],
    ) -> Result<Vec<FileChange>, ProjectError> {
        self.check_chapters_on_disk(texts.iter().map(|(f, _)| f.as_str()))?;
        let mut changes = Vec::new();
        for (file, text) in texts {
            let before = self.text(file).map(str::to_owned);
            self.write_chapter(file, text)?;
            changes.push(FileChange {
                path: file.clone(),
                before,
                after: Some(text.clone()),
            });
        }
        Ok(changes)
    }

    /// 章が開いていて、保存していない変更も、まだ取り込んでいない外部の変更も無く、ディスクの内容が知っている
    /// 内容と同じこと。
    fn check_chapters_on_disk<'a>(
        &self,
        files: impl Iterator<Item = &'a str>,
    ) -> Result<(), ProjectError> {
        for file in files {
            self.check_clean_chapter(file)?;
            let path = self.root.join(file);
            match read_disk(&path) {
                Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => {}
                _ => {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidData,
                        "章が外部で変わっています。取り込んでから書き換えてください",
                    ));
                }
            }
        }
        Ok(())
    }

    /// フロー図の位置を除く（読めない・無ければ何もしない）。除いた位置。
    fn remove_layout_position(&mut self, level: &str, key: &str) -> Option<Point> {
        match remove_layout_key(&self.root, level, key) {
            Ok(Some((point, text))) => {
                self.layout_written = Some(text);
                Some(point)
            }
            _ => None,
        }
    }

    /// スタブを消す内容：消した後の章、抜き出す行、入ってくるジャンプ、残すメモ（ファイルと内容）。
    fn planned_delete(&self, id: &str, keep_memo: bool) -> Result<PlannedDelete, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let ir = crate::analyze(&self.project);
        let (file, start, end) = self.single_scene(&ir, id)?;
        let scene = ir.scenes.iter().find(|s| s.id == id);
        if !scene.is_some_and(|s| s.is_stub) {
            return Err(refused(
                "本文のあるシーンはプロット表示から消せません。本文の画面で消してください"
                    .to_owned(),
            ));
        }
        self.check_clean_chapter(&file)?;
        let text = self.text(&file).unwrap_or_default().to_owned();
        let block = text.get(start..end).unwrap_or_default();
        let new_text = without_block(&text, start, end);
        let incoming = ir
            .edges
            .iter()
            .filter(|e| e.to == id && e.from != id)
            .filter_map(|e| {
                let from = ir.scenes.iter().find(|s| s.id == e.from)?;
                let source = self.project.files.iter().find(|f| f.path == from.file)?;
                let line = source
                    .text
                    .get(..e.span.start)
                    .map_or(1, |h| h.bytes().filter(|&b| b == b'\n').count() + 1);
                Some(Incoming {
                    from: e.from.clone(),
                    file: from.file.clone(),
                    line,
                })
            })
            .collect();
        let memo = if keep_memo {
            let title = scene.map(|s| s.title.clone()).unwrap_or_default();
            let summary = scene.and_then(|s| s.meta.summary.clone());
            let mut body = if title.trim().is_empty() {
                id.to_owned()
            } else {
                title
            };
            if let Some(summary) = summary {
                body.push_str(&format!("\n\n{summary}"));
            }
            body.push_str(&format!(
                "\n\nプロット表示から消したスタブ（{file} の {id}）の元の行：\n\n```\n{}```\n",
                moved_block(block, "\n")
            ));
            let dir = self.root.join(IDEAS_DIR);
            let memo_text = new_idea_text(&body, &[])
                .and_then(|t| {
                    set_field(&t, "status", &serde_json::Value::String("保留".to_owned()))
                })
                .map_err(|e| error(&dir, io::ErrorKind::InvalidInput, &e.to_string()))?;
            Some((new_idea_file(&self.root), memo_text))
        } else {
            None
        };
        let preview = DeletePreview {
            removed: write_preview(&file, &text, start, block),
            incoming,
            memo: memo.as_ref().map(|(f, _)| f.clone()),
            start: effective_start(&ir).as_deref() == Some(id),
        };
        Ok(PlannedDelete {
            file,
            text: new_text,
            preview,
            memo,
        })
    }

    /// スタブを消すときに見せるもの（書かない。消せなければ、消すときと同じ誤り。T4-35）。
    pub fn delete_stub_preview(
        &self,
        id: &str,
        keep_memo: bool,
    ) -> Result<DeletePreview, ProjectError> {
        Ok(self.planned_delete(id, keep_memo)?.preview)
    }

    /// スタブを消す（プロット表示。T4-35）。本文のあるシーンは消さない。`keep_memo` なら、題名と要約と元の行を
    /// アイデアメモ（保留）に残す。入ってくるジャンプは消さない（行き先の無いジャンプ E501 になる）。フロー図の
    /// 位置を除く。
    pub fn delete_stub(&mut self, id: &str, keep_memo: bool) -> Result<PlotEdited, ProjectError> {
        let PlannedDelete {
            file,
            text: new_text,
            memo,
            ..
        } = self.planned_delete(id, keep_memo)?;
        // 章を書けることを先に確認する（メモだけが残らないように）。
        self.check_chapters_on_disk(std::iter::once(file.as_str()))?;
        let mut changes = Vec::new();
        if let Some((memo_file, memo_text)) = &memo {
            let dir = self.root.join(IDEAS_DIR);
            fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
                path: dir.clone(),
                source,
            })?;
            self.write_settings_file(memo_file, memo_text)?;
            self.reset_stale_fields(memo_file);
            changes.push(FileChange {
                path: memo_file.clone(),
                before: None,
                after: Some(memo_text.clone()),
            });
        }
        match self.write_chapters(&[(file.clone(), new_text.clone())]) {
            Ok(written) => changes.extend(written),
            Err(e) => {
                // 章を書けなかったら、作ったメモも消す。
                if let Some((memo_file, _)) = &memo {
                    let _ = fs::remove_file(self.root.join(memo_file));
                    self.settings_written.remove(memo_file);
                }
                return Err(e);
            }
        }
        let layout_removed = self.remove_layout_position("scene", id);
        Ok(PlotEdited {
            written: vec![StoryWritten {
                file,
                text: new_text,
            }],
            changes,
            layout_removed,
            memo: memo.map(|(f, _)| f),
        })
    }

    /// プロット表示の操作を取り消す（T4-35）：`changes` のファイルがすべて書いた後のまま（`after`）なら、
    /// 前の内容（`before`。`None` なら消す）に戻す。本文の章（保存していない変更も、取り込んでいない外部の変更も無いこと）・
    /// アイデアメモ・あらすじだけ。設定DBエントリ／企画書は出自復元を伴う [`Self::restore_entry_files`] を使う。
    /// 1つでも変わっていれば、どれも戻さない。戻した章を返す。
    pub fn restore_files(
        &mut self,
        changes: &[FileChange],
    ) -> Result<Vec<StoryWritten>, ProjectError> {
        self.restore_files_with_provenance(changes, &[], &[])
    }

    /// [`Self::restore_files`] に加えて、AI 採用時の行出自・あらすじ出自も変更前の状態へ追記式で巻き戻す（T5-05）。
    pub fn restore_files_with_provenance(
        &mut self,
        changes: &[FileChange],
        prior_lines: &[PriorLineProvenance],
        prior_fields: &[PriorFieldProvenance],
    ) -> Result<Vec<StoryWritten>, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let mut story_paths = BTreeSet::new();
        let mut restored_line_ids = BTreeSet::new();
        let mut plot_paths = BTreeSet::new();
        for change in changes {
            let path = &change.path;
            if self.file(path).is_some() {
                self.check_clean_chapter(path)?;
                let Some(after) = &change.after else {
                    return Err(refused(format!(
                        "{path} は章なので、作ったり消したりして戻せません"
                    )));
                };
                let on_disk = match read_disk(&self.root.join(path)) {
                    Disk::Text(t) => Some(t),
                    _ => None,
                };
                if self.text(path) != Some(after.as_str())
                    || on_disk.as_deref() != Some(after.as_str())
                {
                    return Err(refused(format!(
                        "{path} が書いた後に変わっているので、戻せません"
                    )));
                }
                if let Some(before) = &change.before {
                    restored_line_ids.extend(crate::ai::line_ids_in(before));
                }
                restored_line_ids.extend(crate::ai::line_ids_in(after));
                story_paths.insert(path.as_str());
            } else if is_idea_path(path) || is_plot_path(path) {
                self.ensure_inside_root(&self.root.join(path))?;
                let on_disk = match read_disk(&self.root.join(path)) {
                    Disk::Text(t) => Some(t),
                    Disk::Missing => None,
                    Disk::Unreadable => {
                        return Err(refused(format!("{path} を読めないので、戻せません")));
                    }
                };
                if on_disk != change.after {
                    return Err(refused(format!(
                        "{path} が書いた後に変わっているので、戻せません"
                    )));
                }
                if is_plot_path(path) {
                    plot_paths.insert(path.as_str());
                }
            } else {
                return Err(refused(format!(
                    "{path} は本文の章でもアイデアメモでもあらすじでもないので、戻しません"
                )));
            }
        }
        // 出自復元レコードを検証・構築する（ファイル書き換え前に不正を除外する）。
        let mut prov_records: Vec<Record> = Vec::new();
        if !prior_lines.is_empty() || !prior_fields.is_empty() {
            let prov_path = self.root.join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため戻せません",
                ));
            }
            let at = provenance_now();
            let mut covered_lines = BTreeSet::new();
            for prior in prior_lines {
                if prior.line.is_empty() || prior.line.chars().any(char::is_control) {
                    return Err(refused("出自の行IDが不正です".to_owned()));
                }
                if story_paths.is_empty() {
                    return Err(refused(
                        "取り消し対象の本文章が無いため行の出自を復元できません".to_owned(),
                    ));
                }
                if !restored_line_ids.contains(&prior.line) {
                    return Err(refused(format!(
                        "取り消し対象の本文に含まれない行ID ^{} の出自は復元できません",
                        prior.line
                    )));
                }
                if let Some(origin) = prior.origin.as_deref()
                    && !matches!(origin, HUMAN | AI | AI_EDITED)
                {
                    return Err(refused(format!("知らない出自「{origin}」は復元できません")));
                }
                if !covered_lines.insert(prior.line.as_str()) {
                    continue;
                }
                let (origin, task, model) = match prior.origin.as_deref() {
                    None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new()),
                    Some(AI) => (AI.to_owned(), prior.task.clone(), prior.model.clone()),
                    Some(AI_EDITED) => (
                        AI_EDITED.to_owned(),
                        prior.task.clone(),
                        prior.model.clone(),
                    ),
                    Some(_) => unreachable!(),
                };
                prov_records.push(Record {
                    line: prior.line.clone(),
                    origin,
                    task,
                    model,
                    at: at.clone(),
                    ..Record::default()
                });
            }
            let mut covered_fields = BTreeSet::new();
            for prior in prior_fields {
                if !plot_paths.contains(prior.file.as_str()) {
                    return Err(refused(format!(
                        "取り消し対象外のファイル {} の出自は復元できません",
                        prior.file
                    )));
                }
                if prior.key.is_empty() || prior.key.chars().any(char::is_control) {
                    return Err(refused("出自の項目名が不正です".to_owned()));
                }
                if let Some(origin) = prior.origin.as_deref()
                    && !matches!(origin, HUMAN | AI | AI_EDITED)
                {
                    return Err(refused(format!("知らない出自「{origin}」は復元できません")));
                }
                if !covered_fields.insert((prior.file.as_str(), prior.key.as_str())) {
                    continue;
                }
                let (origin, task, model) = match prior.origin.as_deref() {
                    None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new()),
                    Some(AI) => (AI.to_owned(), prior.task.clone(), prior.model.clone()),
                    Some(AI_EDITED) => (
                        AI_EDITED.to_owned(),
                        prior.task.clone(),
                        prior.model.clone(),
                    ),
                    Some(_) => unreachable!(),
                };
                prov_records.push(Record {
                    file: Some(prior.file.clone()),
                    key: Some(prior.key.clone()),
                    origin,
                    task,
                    model,
                    at: at.clone(),
                    ..Record::default()
                });
            }
        }
        let mut written = Vec::new();
        let mut committed: Vec<&FileChange> = Vec::new();
        let rollback = |ws: &mut Self, done: &[&FileChange]| -> Vec<String> {
            let mut failed = Vec::new();
            for change in done.iter().rev() {
                let p = &change.path;
                if ws.file(p).is_some() {
                    if let Some(after) = &change.after {
                        if let Err(e) = write_source(&ws.root, p, after) {
                            failed.push(format!("{p}: {e}"));
                        } else {
                            ws.set_buffer(p, after);
                            ws.synced(p, after);
                        }
                    }
                } else if p.starts_with("story/") && p.ends_with(".scn") {
                    if let Some(after) = &change.after {
                        if let Err(e) = write_source(&ws.root, p, after) {
                            failed.push(format!("{p}: {e}"));
                        } else {
                            ws.insert_file(p, after);
                        }
                    }
                } else {
                    match &change.after {
                        Some(after) => {
                            if let Err(e) = write_source(&ws.root, p, after) {
                                failed.push(format!("{p}: {e}"));
                            } else {
                                ws.settings_written.insert(p.clone(), after.clone());
                            }
                        }
                        None => {
                            let full = ws.root.join(p);
                            if let Err(e) = ws.ensure_inside_root(&full).and_then(|()| {
                                fs::remove_file(&full).map_err(|source| ProjectError::Write {
                                    path: full.clone(),
                                    source,
                                })
                            }) {
                                failed.push(format!("{p}: {e}"));
                            } else {
                                ws.settings_written.remove(p);
                            }
                        }
                    }
                }
            }
            failed
        };
        // 書いたときと逆の順に戻す（動かしは「先に足し、後で抜く」ので、戻すときは先に抜いた元を戻す。途中で
        // 書けなくても、シーンがどちらの章にも無いことにならない）。途中失敗または出自追記失敗時は全件ロールバックする。
        for change in changes.iter().rev() {
            let path = &change.path;
            let step_res = if self.file(path).is_some() {
                match (&change.before, &change.after) {
                    (Some(before), _) => self.write_chapter(path, before).map(|()| {
                        written.push(StoryWritten {
                            file: path.clone(),
                            text: before.clone(),
                        });
                    }),
                    (None, Some(after)) => self.delete_chapter_if_unchanged(path, after),
                    (None, None) => Ok(()),
                }
            } else {
                match &change.before {
                    Some(before) => self.write_settings_file(path, before),
                    None => {
                        let full = self.root.join(path);
                        self.ensure_inside_root(&full)
                            .and_then(|()| {
                                fs::remove_file(&full).map_err(|source| ProjectError::Write {
                                    path: full.clone(),
                                    source,
                                })
                            })
                            .map(|()| {
                                self.settings_written.remove(path);
                            })
                    }
                }
            };
            if let Err(err) = step_res {
                let rb_errs = rollback(self, &committed);
                if rb_errs.is_empty() {
                    return Err(err);
                }
                return Err(refused(format!(
                    "{err}（さらに巻き戻しにも失敗しました：{}）",
                    rb_errs.join("、")
                )));
            }
            committed.push(change);
        }
        if !prov_records.is_empty()
            && let Err(err) = append_provenance(&self.root, &prov_records)
        {
            let rb_errs = rollback(self, &committed);
            if rb_errs.is_empty() {
                return Err(err);
            }
            return Err(refused(format!(
                "出自の復元に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{}",
                rb_errs.join("、")
            )));
        }
        Ok(written)
    }

    /// 章が開いている本文のファイルで、保存していない変更も、まだ取り込んでいない外部の変更も無いこと。
    fn check_clean_chapter(&self, file: &str) -> Result<(), ProjectError> {
        let path = self.root.join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        if self.is_dirty(file) || self.pending.contains_key(file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidInput,
                "この章には保存していない変更があります。保存してから書き足してください",
            ));
        }
        Ok(())
    }

    /// 章の `at`（バイト位置）に `added` を入れて書く（前後の内容は1バイトも変えない）。書いた内容を返す。
    fn insert_scene(&mut self, file: &str, at: usize, added: &str) -> Result<String, ProjectError> {
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&self.root.join(file)));
        };
        let (Some(head), Some(tail)) = (current.get(..at), current.get(at..)) else {
            return Err(error(
                &self.root.join(file),
                io::ErrorKind::InvalidInput,
                "書き込む位置が章の中にありません",
            ));
        };
        let text = format!("{head}{added}{tail}");
        self.write_chapter(file, &text)?;
        Ok(text)
    }

    /// 章をまるごと `text` にして書く。ディスクの内容が知っている内容と違えば（まだ取り込んでいない外部の変更）、
    /// 書かない。
    fn write_chapter(&mut self, file: &str, text: &str) -> Result<(), ProjectError> {
        let path = self.root.join(file);
        match read_disk(&path) {
            Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => {}
            _ => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "章が外部で変わっています。取り込んでから書き足してください",
                ));
            }
        }
        write_source(&self.root, file, text)?;
        self.set_buffer(file, text);
        self.synced(file, text);
        Ok(())
    }
}

/// 章の末尾にシーンを足すときの区切り（前の行と空行で分ける。もう空行で終わっていれば足さない）。
fn scene_separator(text: &str, nl: &str) -> String {
    let mut out = String::new();
    if !text.is_empty() && !text.ends_with('\n') {
        out.push_str(nl);
    }
    let blank_end =
        text.trim_end_matches(['\r', '\n']).is_empty() || text.ends_with(&format!("{nl}{nl}"));
    if !blank_end {
        out.push_str(nl);
    }
    out
}

/// 開始シーン：`start_scene` がシーンの一覧にあればそれ、無ければ最初のシーン（仕様書16節の到達性と同じ）。
fn effective_start(ir: &crate::ir::Ir) -> Option<String> {
    ir.start_scene
        .clone()
        .filter(|s| ir.scenes.iter().any(|x| &x.id == s))
        .or_else(|| ir.scenes.first().map(|s| s.id.clone()))
}

/// 実制作 YAML ファイルの変更前後（`before` → `after`）で値またはハッシュが変わったキー集合を算出する（T6-11・T6-12、D105）。
fn production_changed_keys(
    path_str: &str,
    before: Option<&str>,
    after: &str,
) -> Result<BTreeSet<String>, ProjectError> {
    let refused = ProjectError::Refused;
    let mut changed = BTreeSet::new();
    if path_str == crate::comments::COMMENTS_FILE {
        let before_map = match before {
            Some(text) => crate::comments::parse_comments(text).map_err(|e| {
                refused(format!(
                    "{path_str} の戻し先を YAML として読めないため戻せません：{e}"
                ))
            })?,
            None => BTreeMap::new(),
        };
        let after_map = crate::comments::parse_comments(after).map_err(|e| {
            refused(format!(
                "{path_str} の変更後の内容を YAML として読めないため戻せません：{e}"
            ))
        })?;
        for key in before_map.keys().chain(after_map.keys()) {
            let b = before_map
                .get(key)
                .map(|c| (c.text.as_str(), c.kind.as_deref()));
            let a = after_map
                .get(key)
                .map(|c| (c.text.as_str(), c.kind.as_deref()));
            if b != a {
                changed.insert(key.clone());
            }
        }
        return Ok(changed);
    }

    let Some(lang) = path_str
        .strip_prefix(&format!("{}/", crate::i18n::I18N_DIR))
        .and_then(|rest| rest.strip_suffix(".yaml"))
    else {
        return Err(refused(format!(
            "{path_str} は翻訳・行コメントファイルではないため戻せません"
        )));
    };
    let before_map = match before {
        Some(text) => crate::i18n::parse_translation_key_states(lang, text).map_err(|e| {
            refused(format!(
                "{path_str} の戻し先を YAML として読めないため戻せません：{e}"
            ))
        })?,
        None => BTreeMap::new(),
    };
    let after_map = crate::i18n::parse_translation_key_states(lang, after).map_err(|e| {
        refused(format!(
            "{path_str} の変更後の内容を YAML として読めないため戻せません：{e}"
        ))
    })?;
    for key in before_map.keys().chain(after_map.keys()) {
        if before_map.get(key) != after_map.get(key) {
            changed.insert(key.clone());
        }
    }
    Ok(changed)
}

/// 出自追記失敗時のロールバックで、直前に書き込んだ内容（`expected_after`）がまだディスク上に残っているときだけ
/// 元の内容（`rollback_to`）へ巻き戻す。外部編集と競合していれば上書きせずエラーを返す。
fn safe_rollback_write(
    root: &Path,
    file: &str,
    expected_after: &str,
    rollback_to: &str,
) -> Result<(), String> {
    let full =
        crate::comments::ensure_no_symlink_components(root, file).map_err(|e| e.to_string())?;
    match read_disk(&full) {
        Disk::Text(on_disk) if on_disk == expected_after => {
            write_source(root, file, rollback_to).map_err(|e| e.to_string())
        }
        _ => Err(format!(
            "{file} が外部で変更されたため自動巻き戻しを中止しました"
        )),
    }
}

/// 新規作成したファイルの出自追記失敗時のロールバック。直前に書いた内容のままなら削除する。
fn safe_rollback_remove(root: &Path, file: &str, expected_after: &str) -> Result<(), String> {
    let full =
        crate::comments::ensure_no_symlink_components(root, file).map_err(|e| e.to_string())?;
    match read_disk(&full) {
        Disk::Text(on_disk) if on_disk == expected_after => {
            fs::remove_file(&full).map_err(|e| format!("{file}: {e}"))
        }
        Disk::Missing => Ok(()),
        _ => Err(format!(
            "{file} が外部で変更されたため自動削除を中止しました"
        )),
    }
}

/// 存在しないはずの設定ファイルを `create_new(true)` で原子的に新規作成する（TOCTOU 上書き防止）。
/// 既に存在していれば `Ok(false)` を返す。
fn create_new_file_atomic(full: &Path, text: &str) -> Result<bool, ProjectError> {
    let mut handle = match OpenOptions::new().write(true).create_new(true).open(full) {
        Ok(h) => h,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(source) => {
            return Err(ProjectError::Write {
                path: full.to_owned(),
                source,
            });
        }
    };
    if let Err(source) = handle
        .write_all(text.as_bytes())
        .and_then(|()| handle.flush())
    {
        drop(handle);
        let _ = fs::remove_file(full);
        return Err(ProjectError::Write {
            path: full.to_owned(),
            source,
        });
    }
    Ok(true)
}

/// 行差分提案を採用した本文をプロジェクト全体で再解析し、新規エラー（`E*`）・未宣言変数（`W602`）・
/// 話者解決不能（`W202`）・意図しないフロー辺変化を持ち込む場合は拒否理由を返す（T6-06、D103）。
fn proposal_semantic_problem(
    project: &Project,
    base_ir: &crate::Ir,
    file: &str,
    new_text: &str,
) -> Option<String> {
    let mut trial = project.clone();
    if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
        f.text = new_text.to_owned();
    }
    let trial_ir = crate::analyze(&trial);
    // 既存の 1 件を別の新規エラー／警告へすり替えるケースも見逃さないよう、(code, file, message) の多重集合で比較する。
    let has_new = |pred: fn(&str) -> bool| {
        let mut base_counts: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
        for d in &base_ir.diagnostics {
            if pred(d.code) {
                *base_counts
                    .entry((d.code, d.file.as_str(), d.message.as_str()))
                    .or_insert(0) += 1;
            }
        }
        let mut trial_counts: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
        for d in &trial_ir.diagnostics {
            if pred(d.code) {
                *trial_counts
                    .entry((d.code, d.file.as_str(), d.message.as_str()))
                    .or_insert(0) += 1;
            }
        }
        trial_counts
            .iter()
            .any(|(k, &count)| count > base_counts.get(k).copied().unwrap_or(0))
    };
    if has_new(|c| c.starts_with('E')) {
        return Some("採用すると構文や参照のエラー（E）が増えるため採用しません".to_owned());
    }
    if has_new(|c| c == "W602") {
        return Some("採用すると未宣言の変数の警告（W602）が増えるため採用しません".to_owned());
    }
    if has_new(|c| c == "W202") {
        return Some("採用すると話者を解決できない台詞（W202）が増えるため採用しません".to_owned());
    }
    // 選択肢の条件（`cond_text`）や表示文（`label`）の修正は許容しつつ、飛び先・種別・文脈の変化は拒否する。
    fn edge_shape(ir: &crate::Ir) -> Vec<(&str, &str, &str, &str)> {
        ir.edges
            .iter()
            .map(|e| (e.from.as_str(), e.to.as_str(), e.kind, e.via))
            .collect()
    }
    if edge_shape(&trial_ir) != edge_shape(base_ir) {
        return Some(
            "採用するとシーンの流れ（行き先や分岐の構造）が変わるため採用しません".to_owned(),
        );
    }
    None
}

/// 章の本文を `text` にすると、その章の誤り（E）が増えるなら、その理由。
fn more_errors(project: &Project, file: &str, text: &str) -> Option<String> {
    let errors = |p: &Project| {
        crate::analyze(p)
            .diagnostics
            .into_iter()
            .filter(|d| d.file == file && d.code.starts_with('E'))
            .count()
    };
    let before = errors(project);
    let mut trial = project.clone();
    if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
        f.text = text.to_owned();
    }
    (errors(&trial) > before).then(|| "書き足すと章の誤り（E）が増えるので、書きません".to_owned())
}

/// 型定義の内容を、型 `type_id` の名前 `name` の新しい型としてコピーしたもの（T4-9）。名前を替えて `builtin` を除き
/// （[`retitle_type`]）、読み直して、名前が替わり、`builtin` が無く、元と同じ項目を読めることを確認する。
fn copied_type(source: &str, type_id: &str, name: &str) -> Result<String, ProjectError> {
    let unsupported = || {
        ProjectError::Refused(
            "この型は、名前か builtin の書き方のせいでコピーできません。ソース表示で内容をコピーしてください"
                .to_owned(),
        )
    };
    let Some(from) = parse_entry_type(type_id, source).0 else {
        return Err(ProjectError::Refused(
            "元の型の定義を YAML として読めません。直してからコピーしてください".to_owned(),
        ));
    };
    let text = retitle_type(source, name).map_err(|_| unsupported())?;
    match parse_entry_type(type_id, &text).0 {
        Some(to) if to.name == name && to.builtin.is_none() && to.fields == from.fields => Ok(text),
        _ => Err(unsupported()),
    }
}

/// 設定DBのエントリ（`bible/entries/<型>/<ID>.md`）または企画書（`concept.md`）の安全な相対パスか。
fn is_entry_or_concept_path(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    let safe = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.contains('\\');
    match parts.as_slice() {
        [CONCEPT_FILE] => true,
        ["bible", "entries", type_id, name] => safe(type_id) && safe(name) && name.ends_with(".md"),
        _ => false,
    }
}

fn snapshot_plain_value(value: &serde_json::Value) -> Option<String> {
    let text = match value {
        serde_json::Value::Null => return None,
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(snapshot_plain_value)
            .collect::<Vec<_>>()
            .join("、"),
        other => other.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// 本文内に連続バッククォートが含まれていても壊れない Markdown コードフェンス文字列を返す。
fn safe_markdown_fence(text: &str) -> String {
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            cur += 1;
            max_run = max_run.max(cur);
        } else {
            cur = 0;
        }
    }
    "`".repeat(max_run.max(2) + 1)
}
