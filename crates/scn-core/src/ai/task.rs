//! AIタスクの定義（`ai/*.yaml`。T3-6、D067）：形を読み、誤りは設定ファイルの診断（E802）にして続ける。
//! 接続先の名前（`model`）と `checks` の名前は、使うときに確認する。

use serde::{Deserialize, Serialize};
use yaml_serde::Value;

/// 関わり方の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskLevel {
    Review,
    Propose,
    Generate,
    Auto,
}

impl TaskLevel {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "review" => Some(Self::Review),
            "propose" => Some(Self::Propose),
            "generate" => Some(Self::Generate),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    /// 本文に書き込む段階（生成と自律）。
    pub fn writes(self) -> bool {
        matches!(self, Self::Generate | Self::Auto)
    }

    /// 段階の既定の出力。
    fn default_output(self) -> TaskOutput {
        match self {
            Self::Review => TaskOutput::Findings,
            Self::Propose => TaskOutput::Diff,
            Self::Generate | Self::Auto => TaskOutput::Draft,
        }
    }
}

/// 出力の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskOutput {
    /// 行IDつきの指摘（指摘の段階）。
    Findings,
    /// シーンの要約（指摘の段階。`.cache/` に入れる）。
    Summary,
    /// 行IDつきの差分（提案の段階）。
    Diff,
    /// 提案ノード（スタブシーンの案。提案の段階）。
    Proposals,
    /// 本文への書き込み（生成と自律）。
    Draft,
    /// アイデアメモの分類案（指摘の段階。T3-10）。
    Ideas,
    /// 企画書の下書き（生成の段階。空いている項目にだけ書き、値のある項目は提案。T4-4）。
    Concept,
    /// 設定の下書き（生成の段階。足りないエントリを作り、空いている項目に書く。T4-5）。
    Entries,
    /// アイデアの候補（提案の段階。人が選んだものだけをアイデアメモとして足す。T4-29）。
    #[serde(rename = "idea_candidates")]
    IdeaCandidates,
    /// あらすじ（生成の段階は空いていれば書き、あれば案。提案の段階はいつも案。T4-37）。
    Plot,
    /// プロットのカード案（題名と要約。提案の段階。挿入位置ならスタブとして足し、カードなら要約の案。T4-38）。
    #[serde(rename = "plot_candidates")]
    PlotCandidates,
    /// 設定DBエントリの項目群の複数案（提案の段階。T4-39、D095）。
    #[serde(rename = "field_candidates")]
    FieldCandidates,
    /// 設定DBエントリへの問い返し質問（指摘の段階。T4-39、D095）。
    #[serde(rename = "entry_questions")]
    EntryQuestions,
    /// キャラクターの試し掛け合い（自由テキスト。提案の段階。T4-39、D095）。
    Dialogue,
    /// 設定変更の影響範囲スキャン指摘（指摘の段階。T4-41、D096）。
    #[serde(rename = "impact_findings")]
    ImpactFindings,
    /// カーソル位置の続き複数方向提案（提案の段階。T5-07、D098）。
    #[serde(rename = "continuation_candidates")]
    ContinuationCandidates,
    /// 行 ID ベースの多言語翻訳提案（提案の段階。T6-11、D105）。
    Translations,
    /// 行 ID ベースの収録演技メモ提案（提案の段階。T6-12、D105）。
    #[serde(rename = "acting_notes")]
    ActingNotes,
}

impl TaskOutput {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "findings" => Some(Self::Findings),
            "summary" => Some(Self::Summary),
            "diff" => Some(Self::Diff),
            "proposals" => Some(Self::Proposals),
            "draft" => Some(Self::Draft),
            "ideas" => Some(Self::Ideas),
            "concept" => Some(Self::Concept),
            "entries" => Some(Self::Entries),
            "idea_candidates" => Some(Self::IdeaCandidates),
            "plot" => Some(Self::Plot),
            "plot_candidates" => Some(Self::PlotCandidates),
            "field_candidates" => Some(Self::FieldCandidates),
            "entry_questions" => Some(Self::EntryQuestions),
            "dialogue" => Some(Self::Dialogue),
            "impact_findings" => Some(Self::ImpactFindings),
            "continuation_candidates" => Some(Self::ContinuationCandidates),
            "translations" => Some(Self::Translations),
            "acting_notes" => Some(Self::ActingNotes),
            _ => None,
        }
    }

    fn fits(self, level: TaskLevel) -> bool {
        match level {
            TaskLevel::Review => matches!(
                self,
                Self::Findings
                    | Self::Summary
                    | Self::Ideas
                    | Self::EntryQuestions
                    | Self::ImpactFindings
            ),
            TaskLevel::Propose => {
                matches!(
                    self,
                    Self::Diff
                        | Self::Proposals
                        | Self::IdeaCandidates
                        | Self::Plot
                        | Self::PlotCandidates
                        | Self::FieldCandidates
                        | Self::Dialogue
                        | Self::ContinuationCandidates
                        | Self::Translations
                        | Self::ActingNotes
                )
            }
            TaskLevel::Generate => {
                matches!(
                    self,
                    Self::Draft | Self::Concept | Self::Entries | Self::Plot
                )
            }
            TaskLevel::Auto => self == Self::Draft,
        }
    }
}

/// 文脈の項目（`context` の1つ）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContextItem {
    /// 今のシーンの本文（行IDつき）。
    Scene,
    /// 登場キャラのエントリ。`fields` が無ければ全部（項目と本文）、あれば書いた項目だけ（`characters.speech` など）。
    Characters { fields: Option<Vec<String>> },
    /// 言及された用語（キャラクター以外のエントリ）。
    Terms,
    /// 関係する変数の定義。
    Variables,
    /// 前のシーンまでの要約。
    PreviousSummaries,
    /// 企画書（`concept.md`）。
    Concept,
    /// あらすじ（`plot/*.md`）：対象のルート（無ければ今のシーンのルート）のもの。どちらも無ければすべて（T4-36）。
    Plot,
    /// プロットの並び（コアが計算する。ルートの列ごとのカードの並び・状態・字数・出口と数、伏線の仕込みと回収の位置、
    /// 案を出す位置のマーク。対象のルートがあればその列だけ。T4-38）。
    PlotOrder,
    /// 文体（`style.md`）。
    Style,
    /// ルートごとの要約。
    RouteSummaries,
    /// 章ごとの要約。
    ChapterSummaries,
    /// シーンごとの要約。
    SceneSummaries,
    /// コアが計算した構造の検証の結果（ルートの分量、エンディングへの到達、結果が同じになる選択肢、流れと伏線の
    /// 診断。T3-10）。
    Structure,
    /// アイデアメモ（`ideas/*.md`）の一覧（T3-10）。
    Ideas,
    /// 設定DBの型と項目（T4-5）。
    Types,
    /// 不足している設定と、空いている項目のあるエントリ（T4-5。コアが求める）。
    MissingEntries,
    /// 対象の設定DBエントリ全文・型の定義・直接関連エントリ（削らない保護節。T4-39、D095）。
    TargetEntry,
    /// 対象エントリの影響範囲（コアの逆引き計算：登場シーン・あらすじ・関連設定・変数。T4-41、D096）。
    ImpactScope,
}

impl ContextItem {
    /// 項目の名前（`context` に書く名前）。
    pub fn name(&self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Characters { .. } => "characters",
            Self::Terms => "terms",
            Self::Variables => "variables",
            Self::PreviousSummaries => "previous_summaries",
            Self::Concept => "concept",
            Self::Plot => "plot",
            Self::PlotOrder => "plot_order",
            Self::Style => "style",
            Self::RouteSummaries => "route_summaries",
            Self::ChapterSummaries => "chapter_summaries",
            Self::SceneSummaries => "scene_summaries",
            Self::Structure => "structure",
            Self::Ideas => "ideas",
            Self::Types => "types",
            Self::MissingEntries => "missing_entries",
            Self::TargetEntry => "target_entry",
            Self::ImpactScope => "impact_scope",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "scene" => Self::Scene,
            "characters" => Self::Characters { fields: None },
            "terms" => Self::Terms,
            "variables" => Self::Variables,
            "previous_summaries" => Self::PreviousSummaries,
            "concept" => Self::Concept,
            "plot" => Self::Plot,
            "plot_order" => Self::PlotOrder,
            "style" => Self::Style,
            "route_summaries" => Self::RouteSummaries,
            "chapter_summaries" => Self::ChapterSummaries,
            "scene_summaries" => Self::SceneSummaries,
            "structure" => Self::Structure,
            "ideas" => Self::Ideas,
            "types" => Self::Types,
            "missing_entries" => Self::MissingEntries,
            "target_entry" => Self::TargetEntry,
            "impact_scope" => Self::ImpactScope,
            _ => return None,
        })
    }
}

/// 書き込んでよい範囲（生成と自律）。
pub const SCOPE_EMPTY_ONLY: &str = "empty_only";

/// `output: diff` タスクで提案を受け入れる範囲の制約（定義のファイルには書かない。T5-05・T5-07）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "lines", rename_all = "snake_case")]
pub enum DiffScope {
    /// 指定した行ID（対象シーン内）だけを提案対象とする。
    LineIds(Vec<String>),
    /// 行IDのない選択範囲の言い換え（`line == "selection"` のみ、複数行 `after` 可）。
    Selection,
}

/// AIタスクの定義。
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
    /// 文脈の項目（書いた順。同じ項目は1つにまとめる）。
    pub context: Vec<ContextItem>,
    pub output: TaskOutput,
    /// 書き込んでよい範囲（生成と自律だけ。今は `empty_only`）。
    pub scope: Option<String>,
    /// 大きな実行のブランチ名のひな形（`ai/{task}-{date}`）。
    pub branch: Option<String>,
    /// 自律で通す点検（`check` と、ほかのタスクの名前）。
    pub checks: Vec<String>,
    pub max_iterations: Option<u32>,
    /// 1回の実行のトークン数の上限（`budget.tokens`）。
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
    /// 対象の設定DBエントリ（キャラ深掘りAIなど。定義のファイルには書かない。文脈の `target_entry` が使う。T4-39）。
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
    /// `impact_fix_scene` 等で提案を限定する対象シーンID（定義のファイルには書かない。T5-05）。
    #[serde(skip)]
    pub target_scene: Option<String>,
    /// `impact_fix_scene` 等で指摘された行ID（存在確認用。定義のファイルには書かない。T5-05）。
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

/// 組み込みの AI タスク定義（31種。ひな形から読む。D093・D095・D096・D103・D105）。
pub fn builtin_tasks() -> Vec<AiTask> {
    crate::scaffold::builtin_task_templates()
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

/// プロジェクトの有効な AI タスク一覧（破損した `ai/*.yaml` の ID は組み込みで置き換えない。D093）。
pub fn effective_tasks_for(project: &crate::Project) -> Vec<AiTask> {
    effective_tasks_excluding(&project.ai_tasks, &project.broken_ai_tasks)
}

/// 読んだ定義と、誤り（キーの名前と、通知する文）。
pub fn parse_task(id: &str, path: &str, root: &Value) -> (AiTask, Vec<(&'static str, String)>) {
    let mut problems: Vec<(&'static str, String)> = Vec::new();
    let text = |key: &'static str, problems: &mut Vec<(&'static str, String)>| match root.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            problems.push((
                key,
                format!("{path} の {key} は文字列で書きます。読み飛ばします"),
            ));
            None
        }
    };
    let name = text("name", &mut problems).unwrap_or_else(|| id.to_owned());
    let level = match text("level", &mut problems) {
        None => TaskLevel::Review,
        Some(level) => TaskLevel::parse(&level).unwrap_or_else(|| {
            problems.push((
                "level",
                format!(
                    "{path} の level「{level}」は review・propose・generate・auto のどれかで書きます。review として扱います"
                ),
            ));
            TaskLevel::Review
        }),
    };
    let model = text("model", &mut problems);
    let output = match text("output", &mut problems) {
        None => level.default_output(),
        Some(output) => match TaskOutput::parse(&output) {
            Some(o) if o.fits(level) => o,
            Some(_) => {
                problems.push((
                    "output",
                    format!(
                        "{path} の output「{output}」は、level に合いません（review は findings・summary・ideas・entry_questions・impact_findings、propose は diff・proposals・idea_candidates・plot・plot_candidates・field_candidates・dialogue・continuation_candidates・translations・acting_notes、generate は draft・concept・entries・plot、auto は draft）。既定の形にします"
                    ),
                ));
                level.default_output()
            }
            None => {
                problems.push((
                    "output",
                    format!(
                        "{path} の output「{output}」は既知の出力の形（findings・summary・diff・proposals・draft・ideas・concept・entries・idea_candidates・plot・plot_candidates・field_candidates・entry_questions・dialogue・impact_findings・continuation_candidates・translations・acting_notes）ではありません。既定の形にします"
                    ),
                ));
                level.default_output()
            }
        },
    };
    let context = match root.get("context") {
        None | Some(Value::Null) => vec![ContextItem::Scene],
        Some(Value::Sequence(items)) => context_items(path, items, &mut problems),
        Some(_) => {
            problems.push((
                "context",
                format!("{path} の context は項目の名前のリストで書きます。scene だけを使います"),
            ));
            vec![ContextItem::Scene]
        }
    };
    let scope = match text("scope", &mut problems) {
        Some(scope) if scope == SCOPE_EMPTY_ONLY => Some(scope),
        Some(scope) => {
            problems.push((
                "scope",
                format!(
                    "{path} の scope「{scope}」には対応していません（{SCOPE_EMPTY_ONLY}）。{SCOPE_EMPTY_ONLY} として扱います"
                ),
            ));
            Some(SCOPE_EMPTY_ONLY.to_owned())
        }
        None => None,
    };
    let scope = if level.writes() {
        scope.or_else(|| Some(SCOPE_EMPTY_ONLY.to_owned()))
    } else {
        scope
    };
    let branch = text("branch", &mut problems);
    let checks = match root.get("checks") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(items)) => {
            let mut out = Vec::new();
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    _ => problems.push((
                        "checks",
                        format!("{path} の checks は名前の文字列で書きます。読み飛ばします"),
                    )),
                }
            }
            out
        }
        Some(_) => {
            problems.push((
                "checks",
                format!("{path} の checks は名前のリストで書きます。読み飛ばします"),
            ));
            Vec::new()
        }
    };
    let max_iterations = match root.get("max_iterations") {
        None | Some(Value::Null) => None,
        Some(v) => match v
            .as_u64()
            .filter(|n| *n > 0)
            .and_then(|n| u32::try_from(n).ok())
        {
            Some(n) => Some(n),
            None => {
                problems.push((
                    "max_iterations",
                    format!("{path} の max_iterations は正の整数で書きます。読み飛ばします"),
                ));
                None
            }
        },
    };
    let budget_tokens = match root.get("budget") {
        None | Some(Value::Null) => None,
        Some(Value::Mapping(map)) => match map.get("tokens") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_u64().filter(|n| *n > 0) {
                Some(n) => Some(n),
                None => {
                    problems.push((
                        "budget",
                        format!("{path} の budget.tokens は正の整数で書きます。読み飛ばします"),
                    ));
                    None
                }
            },
        },
        Some(_) => {
            problems.push((
                "budget",
                format!("{path} の budget は {{ tokens: 数 }} の形で書きます。読み飛ばします"),
            ));
            None
        }
    };
    let prompt = text("prompt", &mut problems).filter(|p| !p.trim().is_empty());
    if prompt.is_none() && !problems.iter().any(|(key, _)| *key == "prompt") {
        problems.push((
            "prompt",
            format!("{path} に prompt がありません。このタスクは実行できません"),
        ));
    }
    (
        AiTask {
            id: id.to_owned(),
            path: path.to_owned(),
            name,
            level,
            model,
            context,
            output,
            scope,
            branch,
            checks,
            max_iterations,
            budget_tokens,
            prompt,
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
        },
        problems,
    )
}

/// `context` の項目を読む。`characters.<項目>` は1つの `characters` にまとめる（`characters` があれば全部）。
fn context_items(
    path: &str,
    items: &[Value],
    problems: &mut Vec<(&'static str, String)>,
) -> Vec<ContextItem> {
    let mut out: Vec<ContextItem> = Vec::new();
    for item in items {
        let Value::String(name) = item else {
            problems.push((
                "context",
                format!("{path} の context の項目は名前の文字列で書きます。読み飛ばします"),
            ));
            continue;
        };
        let parsed = match name.split_once('.') {
            Some(("characters", field)) if !field.is_empty() => Some(ContextItem::Characters {
                fields: Some(vec![field.to_owned()]),
            }),
            _ => ContextItem::parse(name),
        };
        let Some(parsed) = parsed else {
            problems.push((
                "context",
                format!(
                    "{path} の context の「{name}」は知らない項目です（scene・characters・characters.<項目>・terms・variables・previous_summaries・concept・plot・plot_order・style・route_summaries・chapter_summaries・scene_summaries・structure・ideas・types・missing_entries・target_entry・impact_scope）。読み飛ばします"
                ),
            ));
            continue;
        };
        match (&parsed, out.iter_mut().find(|i| i.name() == parsed.name())) {
            (_, None) => out.push(parsed),
            (
                ContextItem::Characters { fields: new },
                Some(ContextItem::Characters { fields: old }),
            ) => match (old.as_mut(), new) {
                (Some(old), Some(new)) => {
                    for field in new {
                        if !old.contains(field) {
                            old.push(field.clone());
                        }
                    }
                }
                // どちらかが全部なら全部。
                _ => *old = None,
            },
            _ => {}
        }
    }
    out
}
