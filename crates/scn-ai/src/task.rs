//! AI タスクの実行時表現（`AiTask`）と組み込みタスク補完（T3-6・D067・D093）。
//!
//! 純粋な `ai/*.yaml` 定義型とパーサは `scn_lang::ai_task`（将来の `scn-lang`）へ分離しており、
//! 本モジュールは実行時の動的コンテキスト（対象ルート・対象エントリ・差分・実制作スナップショット等）と
//! 組み込みひな形タスクの補完を担当する（T8-12 / D107）。

use serde::Serialize;
use yaml_serde::Value;

pub use scn_lang::ai_task::{
    AiTaskDef, ContextItem, DiffScope, SCOPE_EMPTY_ONLY, TaskLevel, TaskOutput, parse_task_def,
};

/// 実行時の AI タスク（YAML 定義の 13 項目＋実行時動的コンテキスト）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiTask {
    /// ファイル名から拡張子を除いたもの（出自の記録の `task`、`checks` が指す名前）。
    pub id: String,
    /// プロジェクトのフォルダからの相対パス。
    pub path: String,
    /// 表示の名前（`name`。無ければ `id`）。
    pub name: String,
    pub level: TaskLevel,
    /// 接続先の名前（`[ai.<名前>]`）。無ければ既定の接続先。
    pub model: Option<String>,
    /// 文脈の項目（書いた順。同じ項目は 1 つにまとめる）。
    pub context: Vec<ContextItem>,
    pub output: TaskOutput,
    /// 書き込んでよい範囲（生成と自律だけ。今は `empty_only`）。
    pub scope: Option<String>,
    /// 大きな実行のブランチ名のひな形（`ai/{task}-{date}`）。
    pub branch: Option<String>,
    /// 自律で通す点検（`check` と、ほかのタスクの名前）。
    pub checks: Vec<String>,
    pub max_iterations: Option<u32>,
    /// 1 回の実行のトークン数の上限（`budget.tokens`）。
    pub budget_tokens: Option<u64>,
    /// 依頼の文。無ければ実行できない（E802）。
    pub prompt: Option<String>,
    /// 対象のルート（ルートの骨格などで選んだもの。定義のファイルには書かない。文脈の `plot` が使う。T4-36）。
    /// `Some(None)` は `route` の無いシーンの列。
    #[serde(skip)]
    pub target_route: Option<Option<String>>,
    /// 案を出す位置（プロットのカード案。定義のファイルには書かない。文脈の `plot_order` がマークを付ける。T4-38）。
    #[serde(skip)]
    pub target_at: Option<super::plot::PlotAt>,
    /// 対象の設定 DB エントリ（キャラ深掘り AI など。定義のファイルには書かない。文脈の `target_entry` が使う。T4-39）。
    #[serde(skip)]
    pub target_entry: Option<super::develop::EntryTarget>,
    /// `field_candidates` で対象を絞る項目キーの一覧（定義のファイルには書かない。T4-39）。
    #[serde(skip)]
    pub target_keys: Option<Vec<String>>,
    /// 影響範囲スキャンで渡す「変更前 → 変更後」差分（定義のファイルには書かない。T4-41）。
    #[serde(skip)]
    pub target_diffs: Option<Vec<super::impact::FieldDiffItem>>,
    /// 影響範囲スキャンで渡す変更概要テキスト（定義のファイルには書かない。T4-41）。
    #[serde(skip)]
    pub change_summary: Option<String>,
    /// `impact_fix_scene` 等で提案を限定する対象シーン ID（定義のファイルには書かない。T5-05）。
    #[serde(skip)]
    pub target_scene: Option<String>,
    /// `impact_fix_scene` 等で指摘された行 ID（存在確認用。定義のファイルには書かない。T5-05）。
    #[serde(skip)]
    pub target_line: Option<String>,
    /// `output: diff` で提案を受け入れる行範囲（定義のファイルには書かない。T5-07）。
    #[serde(skip)]
    pub diff_scope: Option<DiffScope>,
    /// スタブ下書きリファイン時に元の未書込スタブ本文を `# 今のシーン` 文脈へ差し替えるためのテキスト（T6-05、D103）。
    #[serde(skip)]
    pub stub_base_scene_text: Option<String>,
    /// 1 往復リファインが適用された実行か（文脈トリミング時の開示に使う。T6-05、D103）。
    #[serde(skip)]
    pub is_refined: bool,
    /// `draft_entries` を診断修正から呼ぶ際に返却候補を特定の `(type_id, id)` に絞る（T6-06、D103）。
    #[serde(skip)]
    pub filter_entry_target: Option<(String, String)>,
    /// `branch_ideas` を W504（到達不能シーン接続）から呼ぶ際に接続先シーンを固定し新規スタブ追加を抑止する（T6-06、D103）。
    #[serde(skip)]
    pub target_branch_scene: Option<String>,
    /// 多言語翻訳（`translate_scene`）の対象言語コード（履歴表示用。定義ファイルには書かない。T6-11、D105）。
    #[serde(skip)]
    pub target_lang: Option<String>,
    /// 実制作 AI タスク（`translate_scene`・`acting_notes`）の動的文脈・厳格パース用スナップショット（T6-11・T6-12、D105）。
    #[serde(skip)]
    pub production_context: Option<Box<super::production::ProductionContextData>>,
}

impl From<AiTaskDef> for AiTask {
    fn from(def: AiTaskDef) -> Self {
        Self {
            id: def.id,
            path: def.path,
            name: def.name,
            level: def.level,
            model: def.model,
            context: def.context,
            output: def.output,
            scope: def.scope,
            branch: def.branch,
            checks: def.checks,
            max_iterations: def.max_iterations,
            budget_tokens: def.budget_tokens,
            prompt: def.prompt,
            target_route: None,
            target_at: None,
            target_entry: None,
            target_keys: None,
            target_diffs: None,
            change_summary: None,
            target_scene: None,
            target_line: None,
            diff_scope: None,
            stub_base_scene_text: None,
            is_refined: false,
            filter_entry_target: None,
            target_branch_scene: None,
            target_lang: None,
            production_context: None,
        }
    }
}

impl From<&AiTaskDef> for AiTask {
    fn from(def: &AiTaskDef) -> Self {
        Self::from(def.clone())
    }
}

/// 組み込みの AI タスク定義（31 種。ひな形から読む。D093・D095・D096・D103・D105）。
pub fn builtin_tasks() -> Vec<AiTask> {
    scn_workspace::scaffold::builtin_task_templates()
        .into_iter()
        .filter_map(|(id, path, text)| {
            let root: Value = yaml_serde::from_str(text).ok()?;
            let (task, _) = parse_task(id, path, &root);
            Some(task)
        })
        .collect()
}

/// 作品フォルダの `ai/*.yaml` に、無い組み込みタスクを自動で補った一覧（ID の順。同名のファイルがあれば作品側が
/// 優先。D093）。`broken_ids` に入っている（ファイルはあるが構文エラー等で読めなかった）ID は組み込みで
/// 置き換えない。
pub fn effective_tasks_excluding(project_tasks: &[AiTask], broken_ids: &[String]) -> Vec<AiTask> {
    let mut out = project_tasks.to_vec();
    for task in builtin_tasks() {
        if !out.iter().any(|t| t.id == task.id) && !broken_ids.iter().any(|id| id == &task.id) {
            out.push(task);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 作品フォルダの `ai/*.yaml` に、無い組み込みタスクを自動で補った一覧（D093）。
pub fn effective_tasks(project_tasks: &[AiTask]) -> Vec<AiTask> {
    effective_tasks_excluding(project_tasks, &[])
}

/// 作品フォルダの `ai/*.yaml` から読み込んだタスク定義を実行時 [`AiTask`] へ変換する（組み込み補完なし）。
pub fn project_tasks(project: &scn_lang::Project) -> Vec<AiTask> {
    project.ai_tasks.iter().map(AiTask::from).collect()
}

/// プロジェクトの有効な AI タスク一覧（破損した `ai/*.yaml` の ID は組み込みで置き換えない。D093）。
pub fn effective_tasks_for(project: &scn_lang::Project) -> Vec<AiTask> {
    let defs = project_tasks(project);
    effective_tasks_excluding(&defs, &project.broken_ai_tasks)
}

/// 読んだ定義と、誤り（キーの名前と、通知する文）。
pub fn parse_task(id: &str, path: &str, root: &Value) -> (AiTask, Vec<(&'static str, String)>) {
    let (def, problems) = parse_task_def(id, path, root);
    (AiTask::from(def), problems)
}
