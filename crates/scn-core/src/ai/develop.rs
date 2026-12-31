//! キャラクター深掘りAI（T4-39、D095）：観点・項目別の複数案出し、問い返し（質問→回答→更新案）、
//! 試し掛け合いと口調・口癖への反映案。
//!
//! 実装はまずキャラクターに集中しつつ、データ構造（[`FieldCandidate`]・[`EntryQuestion`]・[`EntryTarget`]）は
//! 将来のほかの設定DBの型や企画・プロット、第2段の一括見直し提案へそのまま広げられる素直な形にする。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value, json};

use super::client::OutputSchema;
use super::fielddraft::is_empty_value;
use super::repair::ParseKind;
use super::run::parse_json_items_report;
use super::task::AiTask;
use crate::bible::{FORESHADOW_PAYOFF, FORESHADOW_TYPE, FieldType, check_value};
use crate::ir::Ir;
use crate::project::{Entry, FieldDef, Project};
use crate::provenance::BODY_KEY;

/// 複数案の既定と上限。
const DEFAULT_CANDIDATES: usize = 3;
const MAX_CANDIDATES: usize = 5;
/// 問い返しの質問数の既定と上限。
const DEFAULT_QUESTIONS: usize = 4;
const MAX_QUESTIONS: usize = 6;
/// 回答から作る更新案の既定と上限。
const DEFAULT_ANSWER_CANDIDATES: usize = 1;
const MAX_ANSWER_CANDIDATES: usize = 3;
/// 一括見直し案の既定と上限（T4-40）。
const DEFAULT_OVERHAUL_CANDIDATES: usize = 1;
const MAX_OVERHAUL_CANDIDATES: usize = 3;
/// 試し掛け合いの行数の既定と範囲。
const DEFAULT_DIALOGUE_LINES: usize = 8;
const MIN_DIALOGUE_LINES: usize = 4;
const MAX_DIALOGUE_LINES: usize = 16;
/// `target_related` の文脈に含める直接関連エントリの上限（巨大な作品での文脈膨張を防ぐ）。
const MAX_RELATED_ENTRIES: usize = 12;
/// 保護節 `target_entry` の補助エントリ（話者キャラ・影響修正の変更元）の項目・本文の文字数上限（8K 予算保護）。
const MAX_EXTRA_FIELD_CHARS: usize = 200;
const MAX_EXTRA_BODY_CHARS: usize = 280;

/// 文脈の `target_entry` が指す設定DBエントリ（T4-39・T5-06）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryTarget {
    /// 対象エントリのパス（例：`bible/entries/character/akari.md`）。
    pub path: String,
    /// 試し掛け合いなどの相手エントリのパス（あれば）。
    pub partner: Option<String>,
    /// 対象エントリと一緒に保護節へ含める補助エントリ（関係エントリの話者キャラや、影響修正時の変更元エントリ等）。
    pub extra: Vec<(String, String)>,
}

impl EntryTarget {
    pub fn single(path: String) -> Self {
        Self {
            path,
            partner: None,
            extra: Vec::new(),
        }
    }
}

/// 1つの項目への更新案（キーと、型に合わせて検証・正規化した値）。本文は `key == BODY_KEY`（`"#body"`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldCandidateItem {
    pub key: String,
    pub value: Value,
}

/// 項目群の候補1案（観点別案出し・回答からの更新案・掛け合い反映案の共通形）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldCandidate {
    /// 案の切り口・一言タイトル。
    pub label: String,
    /// 狙いや既存設定とのつながり。
    pub reason: Option<String>,
    /// 提案する項目のリスト（対象型の定義にある項目、または本文 `#body`）。
    pub fields: Vec<FieldCandidateItem>,
}

/// 問い返しの質問1件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryQuestion {
    pub question: String,
    /// この問いで何がはっきりするか（任意）。
    pub intent: Option<String>,
    /// 答えが効きそうな項目キー（任意。対象型に存在するキーと `#body` のみ）。
    pub keys: Vec<String>,
}

/// 観点・項目別の複数案出しのリクエスト（`ai_prepare` / `ai_run` の `route` JSON）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryCandidatesRequest {
    pub entry: String,
    #[serde(default)]
    pub aspect: Option<String>,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
}

/// 問い返しのリクエスト。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryQuestionsRequest {
    pub entry: String,
    #[serde(default)]
    pub focus: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
}

/// 問い返しへの回答1件。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryAnswerItem {
    pub question: String,
    pub answer: String,
    #[serde(default)]
    pub keys: Vec<String>,
}

/// 問い返しへの回答から更新案を作るリクエスト。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryAnswersRequest {
    pub entry: String,
    #[serde(default)]
    pub answers: Vec<EntryAnswerItem>,
    #[serde(default)]
    pub memo: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
}

/// 試し掛け合いのリクエスト。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueRequest {
    pub entry: String,
    #[serde(default)]
    pub partner_entry: Option<String>,
    #[serde(default)]
    pub partner_name: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub lines: Option<usize>,
}

/// 試し掛け合いから口調・口癖等の更新案を抽出するリクエスト。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueReflectRequest {
    pub entry: String,
    pub dialogue: String,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub direction: Option<String>,
}

/// 方針転換・大幅見直しの一括提案リクエスト（T4-40・T5-05・T5-06、D096・D098）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryOverhaulRequest {
    pub entry: String,
    /// どう見直すかの方針転換の指示（必須）。
    pub direction: String,
    /// 変えずに守る項目キー（プロンプトと `target_keys` 除外の両方で強制）。
    #[serde(default)]
    pub keep_keys: Vec<String>,
    /// 明示的に見直す対象項目（空なら `keep_keys` を除く全編集可能項目＋本文）。
    #[serde(default)]
    pub keys: Vec<String>,
    /// 案数（既定 1、上限 3）。
    #[serde(default)]
    pub count: Option<usize>,
    /// 影響確認の指摘から他エントリの修正案を作るとき、変更元エントリのパス（T5-05）。
    #[serde(default)]
    pub source_entry: Option<String>,
    /// 変更元エントリの設定差分（T5-05）。
    #[serde(default)]
    pub source_diffs: Vec<super::impact::FieldDiffItem>,
    /// 変更元エントリの変更概要（T5-05）。
    #[serde(default)]
    pub source_change_summary: Option<String>,
}

/// `output: field_candidates` タスクへ渡すリクエスト種別。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldCandidatesRequest {
    Candidates(EntryCandidatesRequest),
    Answers(EntryAnswersRequest),
    DialogueReflect(DialogueReflectRequest),
    Overhaul(EntryOverhaulRequest),
}

pub(super) fn find_entry<'a>(project: &'a Project, path: &str) -> Result<&'a Entry, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("対象のエントリが選ばれていません".to_owned());
    }
    project
        .bible
        .entries
        .iter()
        .find(|e| e.path == trimmed)
        .ok_or_else(|| format!("設定DBのエントリ {trimmed} がありません"))
}

pub(super) fn entry_display_name(entry: &Entry) -> String {
    entry
        .fields
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| entry.id.clone(), str::to_owned)
}

pub(super) fn entry_type_name<'a>(project: &'a Project, entry: &'a Entry) -> &'a str {
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .map_or(entry.type_id.as_str(), |t| t.name.as_str())
}

pub(super) fn type_context_note(project: &Project, entry: &Entry) -> Option<String> {
    if entry.type_id == project.bible.character_type() {
        return None;
    }
    Some(format!(
        "対象はキャラクターではなく設定DBの「{}」（型ID：{}）エントリです。この型の項目定義に沿って提案・質問・分析してください。",
        entry_type_name(project, entry),
        entry.type_id
    ))
}

/// 関係エントリ等から参照しているキャラクターエントリを項目定義の順で一意に抽出する（T5-06）。
pub(super) fn relationship_characters<'a>(
    project: &'a Project,
    entry: &'a Entry,
) -> Vec<&'a Entry> {
    let char_type = project.bible.character_type();
    let mut out: Vec<&'a Entry> = Vec::new();
    for (target_type, id) in outgoing_refs(project, entry) {
        if target_type != char_type {
            continue;
        }
        if let Some(ch) = project
            .bible
            .entries
            .iter()
            .find(|e| e.type_id == char_type && e.id == id)
            && !out.iter().any(|existing| existing.path == ch.path)
        {
            out.push(ch);
        }
    }
    out
}

/// 型の編集対象項目（`id`・`name`・`status` を除く）。
pub(super) fn editable_fields<'a>(project: &'a Project, type_id: &str) -> Vec<&'a FieldDef> {
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == type_id)
        .map(|t| {
            t.fields
                .iter()
                .filter(|f| !matches!(f.key.as_str(), "id" | "name" | "status"))
                .collect()
        })
        .unwrap_or_default()
}

/// キー文字列を正規化する。
/// 優先順：`#body` → 型の実定義キー（`body` という独自項目があってもシャドウしない）→ 互換エイリアス（`body` / `__body__` / `本文`）→ 一意な日本語ラベル。
fn canonical_key<'a>(defs: &'a [&'a FieldDef], raw: &str) -> Option<String> {
    let key = raw.trim();
    if key.is_empty() || matches!(key, "id" | "name" | "status") {
        return None;
    }
    if key == BODY_KEY {
        return Some(BODY_KEY.to_owned());
    }
    if let Some(def) = defs.iter().find(|f| f.key == key) {
        return Some(def.key.clone());
    }
    if matches!(key, "body" | "__body__" | "本文") {
        return Some(BODY_KEY.to_owned());
    }
    // 小規模なローカルモデルがキーではなく日本語ラベルを返す場合も、重複が無ければ救済する。
    let mut by_label = defs.iter().filter(|f| f.label == key);
    let first = by_label.next()?;
    if by_label.next().is_some() {
        return None;
    }
    Some(first.key.clone())
}

fn describe_keys(defs: &[&FieldDef], keys: &[String]) -> String {
    keys.iter()
        .map(|k| {
            if k == BODY_KEY {
                format!("{BODY_KEY}（本文・Markdown）")
            } else if let Some(def) = defs.iter().find(|f| &f.key == k) {
                let opts = if def.options.is_empty() {
                    String::new()
                } else {
                    format!("。選択肢：{}", def.options.join("・"))
                };
                format!("{}（{}、{}{opts}）", def.key, def.label, def.ty)
            } else {
                k.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("、")
}

/// リクエストのキー一覧を対象型に存在するキーへ正規化・重複除去する。
fn normalize_requested_keys(defs: &[&FieldDef], raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for k in raw {
        if let Some(canon) = canonical_key(defs, k)
            && !out.contains(&canon)
        {
            out.push(canon);
        }
    }
    out
}

/// 「守る項目（`keep_keys`）」を厳密に正規化する。未知のキーや同じ表示名で曖昧なラベルは通知なしに捨てずエラーにする（fail-closed。T4-40）。
fn resolve_keep_keys(defs: &[&FieldDef], raw: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for k in raw {
        let trimmed = k.trim();
        if trimmed.is_empty() || matches!(trimmed, "id" | "name" | "status") {
            continue;
        }
        match canonical_key(defs, trimmed) {
            Some(canon) => {
                if !out.contains(&canon) {
                    out.push(canon);
                }
            }
            None => {
                let label_hits = defs.iter().filter(|f| f.label == trimmed).count();
                if label_hits > 1 {
                    return Err(format!(
                        "守る項目「{trimmed}」は同じ表示名の項目が複数あり特定できません（項目のキーで指定してください）"
                    ));
                }
                return Err(format!("守る項目「{trimmed}」はこの型に存在しません"));
            }
        }
    }
    Ok(out)
}

/// 元の `prompt` があるときだけ追記する（`prompt: None` の破損カスタム YAML を勝手に有効化しない）。
pub(super) fn append_prompt(prompt: Option<String>, extra: &[String]) -> Option<String> {
    prompt.map(|base| format!("{}\n\n{}", base.trim_end(), extra.join("\n")))
}

/// `output: field_candidates` タスクへ、対象エントリとリクエスト内容を差し込む。
pub fn with_field_candidates_request(
    task: &AiTask,
    project: &Project,
    request: &FieldCandidatesRequest,
) -> Result<AiTask, String> {
    match request {
        FieldCandidatesRequest::Candidates(req) => {
            let entry = find_entry(project, &req.entry)?;
            let defs = editable_fields(project, &entry.type_id);
            let keys = normalize_requested_keys(&defs, &req.keys);
            if !req.keys.is_empty() && keys.is_empty() {
                return Err("指定された項目はこの型に存在しません".to_owned());
            }
            let count = req
                .count
                .unwrap_or(DEFAULT_CANDIDATES)
                .clamp(1, MAX_CANDIDATES);
            let mut extra = vec![format!(
                "対象（{}）：{}（{}、{}）",
                entry_type_name(project, entry),
                entry_display_name(entry),
                entry.id,
                entry.path
            )];
            if let Some(note) = type_context_note(project, entry) {
                extra.push(note);
            }
            if let Some(aspect) = req
                .aspect
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                extra.push(format!("観点：{aspect}"));
            }
            if !keys.is_empty() {
                extra.push(format!("対象の項目：{}", describe_keys(&defs, &keys)));
                extra.push(
                    "対象の項目の中から提案してください（対象の項目以外のキーは書かないでください）。"
                        .to_owned(),
                );
            } else {
                extra
                    .push("対象の項目：この型の項目または本文（#body）から関連する項目".to_owned());
            }
            if let Some(dir) = req
                .direction
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                extra.push(format!("方向性：{dir}"));
            }
            extra.push(format!(
                "案の数：{count}案（互いに切り口の違う案にしてください）"
            ));
            let mut t = task.clone();
            t.target_entry = Some(EntryTarget::single(entry.path.clone()));
            t.target_keys = (!keys.is_empty()).then_some(keys);
            t.prompt = append_prompt(t.prompt, &extra);
            Ok(t)
        }
        FieldCandidatesRequest::Answers(req) => {
            let entry = find_entry(project, &req.entry)?;
            let defs = editable_fields(project, &entry.type_id);
            let answered: Vec<&EntryAnswerItem> = req
                .answers
                .iter()
                .filter(|a| !a.answer.trim().is_empty())
                .collect();
            let memo = req.memo.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if answered.is_empty() && memo.is_none() {
                return Err("回答かメモを1つ以上入力してください".to_owned());
            }
            let count = req
                .count
                .unwrap_or(DEFAULT_ANSWER_CANDIDATES)
                .clamp(1, MAX_ANSWER_CANDIDATES);
            let mut extra = vec![format!(
                "対象（{}）：{}（{}、{}）",
                entry_type_name(project, entry),
                entry_display_name(entry),
                entry.id,
                entry.path
            )];
            if let Some(note) = type_context_note(project, entry) {
                extra.push(note);
            }
            if !answered.is_empty() {
                extra.push("【作者の回答】".to_owned());
                for (i, item) in answered.iter().enumerate() {
                    let hint_keys = normalize_requested_keys(&defs, &item.keys);
                    let key_note = if hint_keys.is_empty() {
                        String::new()
                    } else {
                        format!("（関連項目候補：{}）", hint_keys.join("、"))
                    };
                    extra.push(format!(
                        "Q{}{key_note}：{}\nA：{}",
                        i + 1,
                        item.question.trim(),
                        item.answer.trim()
                    ));
                }
            }
            if let Some(memo) = memo {
                extra.push(format!("【作者の補足メモ】\n{memo}"));
            }
            extra.push(format!(
                "案の数：{count}案（回答の内容を反映する項目だけを具体的に提案してください）"
            ));
            let mut t = task.clone();
            t.target_entry = Some(EntryTarget::single(entry.path.clone()));
            t.target_keys = None;
            t.prompt = append_prompt(t.prompt, &extra);
            Ok(t)
        }
        FieldCandidatesRequest::DialogueReflect(req) => {
            let entry = find_entry(project, &req.entry)?;
            let char_type = project.bible.character_type();
            let is_relationship = entry.type_id == "relationship";
            if entry.type_id != char_type && !is_relationship {
                return Err(format!(
                    "掛け合いからの反映はキャラクターまたは関係のエントリを選びます（{} は {}）",
                    entry.path, entry.type_id
                ));
            }
            let dialogue = req.dialogue.trim();
            if dialogue.is_empty() {
                return Err("反映元の掛け合いが空です".to_owned());
            }
            let defs = editable_fields(project, &entry.type_id);
            let mut keys = normalize_requested_keys(&defs, &req.keys);
            if !req.keys.is_empty() && keys.is_empty() {
                return Err("指定された項目はこの型に存在しません".to_owned());
            }
            if keys.is_empty() {
                let preset: &[&str] = if is_relationship {
                    &["from_view", "to_view", "start", "change", "secret"]
                } else {
                    // 既定は話し方関連＋性格（存在するキーのみ）。
                    &[
                        "first_person",
                        "second_person",
                        "speech",
                        "catchphrase",
                        "personality",
                    ]
                };
                let preset_owned: Vec<String> = preset.iter().map(|s| (*s).to_owned()).collect();
                let matched = normalize_requested_keys(&defs, &preset_owned);
                if matched.is_empty() {
                    // 独自項目名の型では全編集可能項目＋本文を対象にする。
                    keys = defs.iter().map(|d| d.key.clone()).collect();
                    keys.push(BODY_KEY.to_owned());
                } else {
                    keys = matched;
                    keys.push(BODY_KEY.to_owned());
                }
            }
            let mut extra = vec![format!(
                "対象（{}）：{}（{}、{}）",
                entry_type_name(project, entry),
                entry_display_name(entry),
                entry.id,
                entry.path
            )];
            if is_relationship {
                extra.push(
                    "対象は関係エントリです。掛け合いに表れた2人の距離感・互いの見方・変化・隠していること等を関係エントリの項目へ抽出してください。"
                        .to_owned(),
                );
            }
            if !keys.is_empty() {
                extra.push(format!("対象の項目：{}", describe_keys(&defs, &keys)));
            }
            if let Some(dir) = req
                .direction
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                extra.push(format!("特に注目したい点：{dir}"));
            }
            extra.push(format!("【試し掛け合い】\n{dialogue}"));
            extra.push(
                "案の数：1案（この掛け合いから抽出した更新案をまとめて返してください）".to_owned(),
            );
            let mut target = EntryTarget::single(entry.path.clone());
            if is_relationship {
                for (i, ch) in relationship_characters(project, entry)
                    .into_iter()
                    .take(2)
                    .enumerate()
                {
                    target
                        .extra
                        .push((format!("関係する話者{}", i + 1), ch.path.clone()));
                }
            }
            let mut t = task.clone();
            t.target_entry = Some(target);
            t.target_keys = (!keys.is_empty()).then_some(keys);
            t.prompt = append_prompt(t.prompt, &extra);
            Ok(t)
        }
        FieldCandidatesRequest::Overhaul(req) => {
            let entry = find_entry(project, &req.entry)?;
            let direction = req.direction.trim();
            if direction.is_empty() {
                return Err("方針転換の指示を入力してください".to_owned());
            }
            let defs = editable_fields(project, &entry.type_id);
            let keep_keys = resolve_keep_keys(&defs, &req.keep_keys)?;
            let all_keys: Vec<String> = defs
                .iter()
                .map(|d| d.key.clone())
                .chain(std::iter::once(BODY_KEY.to_owned()))
                .collect();
            let base_keys = if req.keys.is_empty() {
                all_keys
            } else {
                let normalized = normalize_requested_keys(&defs, &req.keys);
                if normalized.is_empty() {
                    return Err("指定された項目はこの型に存在しません".to_owned());
                }
                normalized
            };
            let allowed_keys: Vec<String> = base_keys
                .into_iter()
                .filter(|k| !keep_keys.contains(k))
                .collect();
            if allowed_keys.is_empty() {
                return Err(
                    "すべての項目が「守る項目」に指定されているため見直し対象がありません"
                        .to_owned(),
                );
            }
            let count = req
                .count
                .unwrap_or(DEFAULT_OVERHAUL_CANDIDATES)
                .clamp(1, MAX_OVERHAUL_CANDIDATES);
            let mut extra = vec![
                format!(
                    "対象（{}）：{}（{}、{}）",
                    entry_type_name(project, entry),
                    entry_display_name(entry),
                    entry.id,
                    entry.path
                ),
                format!("方針転換の指示：{direction}"),
            ];
            if let Some(note) = type_context_note(project, entry) {
                extra.push(note);
            }
            let mut target = EntryTarget::single(entry.path.clone());
            if let Some(src_path) = req
                .source_entry
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let src = find_entry(project, src_path)?;
                if src.path != entry.path {
                    target
                        .extra
                        .push(("変更元の設定エントリ".to_owned(), src.path.clone()));
                }
                let norm_diffs =
                    super::impact::normalize_explicit_diffs(project, src, &req.source_diffs);
                if let Some(diff_block) = super::impact::render_diff_block(
                    project,
                    src,
                    (!norm_diffs.is_empty()).then_some(norm_diffs.as_slice()),
                    req.source_change_summary.as_deref(),
                ) {
                    extra.push(format!(
                        "【変更元エントリ：{}（{}）】\n{diff_block}",
                        entry_display_name(src),
                        src.id
                    ));
                }
            }
            if !keep_keys.is_empty() {
                extra.push(format!(
                    "守る項目（変えてはいけない制約）：{}",
                    describe_keys(&defs, &keep_keys)
                ));
                extra.push(
                    "守る項目の現在の値を前提として維持し、守る項目自体は提案に含めないでください。"
                        .to_owned(),
                );
            }
            if !req.keys.is_empty() || !keep_keys.is_empty() {
                extra.push(format!(
                    "見直し対象の項目：{}",
                    describe_keys(&defs, &allowed_keys)
                ));
            }
            extra.push(format!(
                "案の数：{count}案（方針転換に伴って更新が必要な関連項目だけを整合させて提案してください）"
            ));
            let mut t = task.clone();
            t.target_entry = Some(target);
            t.target_keys = Some(allowed_keys);
            t.prompt = append_prompt(t.prompt, &extra);
            Ok(t)
        }
    }
}

/// `output: entry_questions` タスクへ、対象エントリと観点を差し込む。
pub fn with_entry_questions_request(
    task: &AiTask,
    project: &Project,
    request: &EntryQuestionsRequest,
) -> Result<AiTask, String> {
    let entry = find_entry(project, &request.entry)?;
    let count = request
        .count
        .unwrap_or(DEFAULT_QUESTIONS)
        .clamp(1, MAX_QUESTIONS);
    let mut extra = vec![format!(
        "対象（{}）：{}（{}、{}）",
        entry_type_name(project, entry),
        entry_display_name(entry),
        entry.id,
        entry.path
    )];
    if let Some(note) = type_context_note(project, entry) {
        extra.push(note);
    }
    if let Some(focus) = request
        .focus
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extra.push(format!("特に深掘りしたい点：{focus}"));
    }
    extra.push(format!("質問の数：{count}問前後"));
    let mut t = task.clone();
    t.target_entry = Some(EntryTarget::single(entry.path.clone()));
    t.prompt = append_prompt(t.prompt, &extra);
    Ok(t)
}

/// `output: dialogue` タスクへ、対象キャラ（または関係エントリの2キャラ）・相手キャラ・お題・行数を差し込む。
pub fn with_dialogue_request(
    task: &AiTask,
    project: &Project,
    request: &DialogueRequest,
) -> Result<AiTask, String> {
    let entry = find_entry(project, &request.entry)?;
    let char_type = project.bible.character_type();
    let is_relationship = entry.type_id == "relationship";
    if entry.type_id != char_type && !is_relationship {
        return Err(format!(
            "試し掛け合いの対象はキャラクターまたは関係のエントリを選びます（{} は {}）",
            entry.path, entry.type_id
        ));
    }
    let lines = request
        .lines
        .unwrap_or(DEFAULT_DIALOGUE_LINES)
        .clamp(MIN_DIALOGUE_LINES, MAX_DIALOGUE_LINES);

    let (primary_char, partner, target_extra, mut extra) = if is_relationship {
        let linked = relationship_characters(project, entry);
        let Some(&first) = linked.first() else {
            return Err(
                "関係エントリにキャラクター参照（人物・相手）を設定してから試し掛け合いを実行してください"
                    .to_owned(),
            );
        };
        let explicit_partner = match request
            .partner_entry
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(path) => {
                let p = find_entry(project, path)?;
                if p.path == first.path {
                    return Err("関係するキャラクター2人に同じエントリは選べません".to_owned());
                }
                if p.type_id != char_type {
                    return Err(format!(
                        "掛け合い相手はキャラクターのエントリを選びます（{} は {}）",
                        p.path, p.type_id
                    ));
                }
                Some(p)
            }
            None => linked.get(1).copied(),
        };
        let mut head = vec![
            format!("対象の関係：{}（{}）", entry_display_name(entry), entry.id),
            format!("話者1：{}（{}）", entry_display_name(first), first.id),
        ];
        if let Some(p) = explicit_partner {
            head.push(format!("話者2：{}（{}）", entry_display_name(p), p.id));
        } else if let Some(name) = request
            .partner_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            head.push(format!("話者2：{name}（仮の相手）"));
        } else {
            head.push("話者2：なし（独白、または関係相手を思い浮かべた語りかけ）".to_owned());
        }
        head.push(
            "この関係エントリの距離感・互いの見方・秘密や変化が伝わる掛け合いにしてください。"
                .to_owned(),
        );
        (
            Some(first),
            explicit_partner,
            vec![("関係の話者1".to_owned(), first.path.clone())],
            head,
        )
    } else {
        let partner = match request
            .partner_entry
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(path) => {
                let p = find_entry(project, path)?;
                if p.path == entry.path {
                    return Err(
                        "対象キャラクターと相手キャラクターに同じエントリは選べません".to_owned(),
                    );
                }
                if p.type_id != char_type {
                    return Err(format!(
                        "掛け合い相手はキャラクターのエントリを選びます（{} は {}）",
                        p.path, p.type_id
                    ));
                }
                Some(p)
            }
            None => None,
        };
        let target_name = entry_display_name(entry);
        let mut head = vec![format!("対象キャラクター：{target_name}（{}）", entry.id)];
        if let Some(p) = partner {
            head.push(format!(
                "相手キャラクター：{}（{}）",
                entry_display_name(p),
                p.id
            ));
        } else if let Some(name) = request
            .partner_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            head.push(format!("相手：{name}（仮の相手）"));
        } else {
            head.push("相手：なし（独白、または聞き手への語りかけ）".to_owned());
        }
        (None, partner, Vec::new(), head)
    };
    let _ = primary_char;
    if let Some(topic) = request
        .topic
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extra.push(format!("お題・状況：{topic}"));
    } else {
        extra.push("お題・状況：日常の短いやり取り（関係性と話し方の感触が分かるもの）".to_owned());
    }
    extra.push(format!(
        "分量：台詞を中心に {lines} 行前後（5〜10行程度の短い掛け合い）"
    ));
    let mut t = task.clone();
    t.target_entry = Some(EntryTarget {
        path: entry.path.clone(),
        partner: partner.map(|p| p.path.clone()),
        extra: target_extra,
    });
    t.prompt = append_prompt(t.prompt, &extra);
    Ok(t)
}

/// 項目候補（`field_candidates`）の構造化出力スキーマ。
/// 閉じた配列オブジェクト形にすることで OpenAI / Codex strict JSON Schema・AGY・ローカル LLM のすべてに対応する。
pub fn field_candidates_schema() -> OutputSchema {
    let text = || json!({"type": "string"});
    OutputSchema {
        name: "field_candidates".to_owned(),
        schema: json!({
            "type": "object",
            "properties": {
                "candidates": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": text(),
                            "reason": text(),
                            "fields": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "key": text(),
                                        "value": text(),
                                    },
                                    "required": ["key", "value"],
                                },
                            },
                        },
                        "required": ["label", "fields"],
                    },
                },
            },
            "required": ["candidates"],
        }),
    }
}

/// 問い返し質問（`entry_questions`）の構造化出力スキーマ。
pub fn entry_questions_schema() -> OutputSchema {
    let text = || json!({"type": "string"});
    OutputSchema {
        name: "entry_questions".to_owned(),
        schema: json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": text(),
                            "intent": text(),
                            "keys": {"type": "array", "items": text()},
                        },
                        "required": ["question"],
                    },
                },
            },
            "required": ["questions"],
        }),
    }
}

fn is_ascii_id(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(super) fn extract_paren_id(s: &str) -> Option<&str> {
    for (open, close) in [('（', '）'), ('(', ')')] {
        if let Some(rest) = s.strip_suffix(close)
            && let Some((_, inner)) = rest.rsplit_once(open)
        {
            let id = inner.trim();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}

/// 参照値（ID または名前・`名前（ID）` 形式）をプロジェクトのエントリ／シーン ID に検証つきで解決する。
fn resolve_ref_id(
    project: &Project,
    ir: Option<&Ir>,
    target: &str,
    raw: &str,
) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("参照先が空です".to_owned());
    }
    if target == "scene" {
        let stripped = s.strip_prefix('#').unwrap_or(s).trim();
        let paren = extract_paren_id(s).map(|id| id.strip_prefix('#').unwrap_or(id).trim());
        if let Some(ir) = ir {
            if ir.scenes.iter().any(|sc| sc.id == stripped) {
                return Ok(stripped.to_owned());
            }
            if let Some(id) = paren
                && ir.scenes.iter().any(|sc| sc.id == id)
            {
                return Ok(id.to_owned());
            }
            let mut by_title = ir.scenes.iter().filter(|sc| sc.title == s);
            if let Some(first) = by_title.next()
                && by_title.next().is_none()
            {
                return Ok(first.id.clone());
            }
            return Err(format!("参照先のシーン「{s}」が本文にありません"));
        }
        let candidate = paren.unwrap_or(stripped);
        if is_ascii_id(candidate) {
            return Ok(candidate.to_owned());
        }
        return Err(format!("シーンIDの形（英数字と_）ではありません：{s}"));
    }
    let candidates: Vec<&Entry> = project
        .bible
        .entries
        .iter()
        .filter(|e| e.type_id == target)
        .collect();
    if candidates.iter().any(|e| e.id == s) {
        return Ok(s.to_owned());
    }
    if let Some(id) = extract_paren_id(s)
        && candidates.iter().any(|e| e.id == id)
    {
        return Ok(id.to_owned());
    }
    let mut by_name = candidates.iter().filter(|e| entry_display_name(e) == s);
    if let Some(first) = by_name.next() {
        if by_name.next().is_none() {
            return Ok(first.id.clone());
        }
        return Err(format!("参照先「{s}」が複数あり特定できません"));
    }
    Err(format!("参照先「{s}」（型 {target}）が見つかりません"))
}

/// 箇条書きの接頭辞を1回だけ外す（`-5` や `・・・そうだね` を壊さないよう、直後に空白がある記号だけを対象にする）。
fn strip_single_bullet(line: &str) -> &str {
    let trimmed = line.trim();
    for prefix in ["- ", "* ", "• ", "・ ", "-\t", "*\t", "•\t", "・\t"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    // 単一の `•`（`・` は三点リーダ代用 `・・・` があるため単独＋空白のみ）に限り直後が文字でも外す。
    if let Some(rest) = trimmed.strip_prefix('•')
        && !rest.starts_with('•')
    {
        return rest.trim();
    }
    trimmed
}

fn split_list_string(raw: &str, split_commas: bool, allow_middle_dot_slash: bool) -> Vec<String> {
    let normalized = raw.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    // 構造化出力の string 欄に LLM が JSON 配列文字列（`["a", "b"]`）を書いた場合を救済する。
    if trimmed.starts_with('[')
        && trimmed.ends_with(']')
        && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed)
    {
        let parsed: Vec<String> = arr
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) => {
                    let t = s.trim().to_owned();
                    (!t.is_empty()).then_some(t)
                }
                Value::Number(n) => Some(n.to_string()),
                Value::Bool(b) => Some(b.to_string()),
                _ => None,
            })
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    let lines: Vec<String> = normalized
        .lines()
        .map(strip_single_bullet)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if lines.len() > 1 || !split_commas {
        return lines;
    }
    let Some(single) = lines.into_iter().next() else {
        return Vec::new();
    };
    let split_chars: &[char] = if allow_middle_dot_slash {
        &['、', ',', '，', '・', '/', '／']
    } else {
        &['、', ',', '，']
    };
    single
        .split(split_chars)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn normalize_scalar(
    project: &Project,
    ir: Option<&Ir>,
    ty: &FieldType,
    raw: &Value,
) -> Result<Value, String> {
    match ty {
        FieldType::Text | FieldType::Asset => {
            let s = match raw {
                Value::String(s) => s.trim().to_owned(),
                Value::Number(n) => n.to_string(),
                _ => return Err("文字列で書きます".to_owned()),
            };
            let s = s.replace("\r\n", "\n");
            if s.is_empty() {
                return Err("値が空です".to_owned());
            }
            Ok(Value::String(s))
        }
        FieldType::Longtext => {
            let Some(s) = raw.as_str() else {
                return Err("文字列で書きます".to_owned());
            };
            let norm = s.replace("\r\n", "\n");
            let trimmed = norm.trim();
            if trimmed.is_empty() {
                return Err("値が空です".to_owned());
            }
            Ok(Value::String(trimmed.to_owned()))
        }
        FieldType::Date => {
            let Some(s) = raw.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return Err("日付（YYYY-MM-DD）で書きます".to_owned());
            };
            Ok(Value::String(s.to_owned()))
        }
        FieldType::Select => {
            let Some(s) = raw.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return Err("選択肢から選びます".to_owned());
            };
            Ok(Value::String(s.to_owned()))
        }
        FieldType::Number => match raw {
            Value::Number(n) => Ok(Value::Number(n.clone())),
            Value::String(s) => {
                let t = s.trim();
                if let Ok(i) = t.parse::<i64>() {
                    Ok(Value::Number(Number::from(i)))
                } else {
                    t.parse::<f64>()
                        .ok()
                        .and_then(Number::from_f64)
                        .map(Value::Number)
                        .ok_or_else(|| "数で書きます".to_owned())
                }
            }
            _ => Err("数で書きます".to_owned()),
        },
        FieldType::Bool => match raw {
            Value::Bool(b) => Ok(Value::Bool(*b)),
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "はい" => Ok(Value::Bool(true)),
                "false" | "no" | "いいえ" => Ok(Value::Bool(false)),
                _ => Err("true か false で書きます".to_owned()),
            },
            _ => Err("true か false で書きます".to_owned()),
        },
        FieldType::Ref { target } => {
            let Some(s) = raw.as_str() else {
                return Err("参照先のIDで書きます".to_owned());
            };
            resolve_ref_id(project, ir, target, s).map(Value::String)
        }
        FieldType::List { .. } | FieldType::Multiselect => Err("型に合わない値です".to_owned()),
    }
}

fn normalize_field_value(
    project: &Project,
    ir: Option<&Ir>,
    type_id: &str,
    def: &FieldDef,
    raw: &Value,
) -> Result<Value, String> {
    if raw.is_null() {
        return Err("値が空".to_owned());
    }
    // 伏線の回収（foreshadow.payoff）は ref<scene> だがシーンIDのリストも受け付ける（fielddraft.rs と統一）。
    if type_id == FORESHADOW_TYPE && def.key == FORESHADOW_PAYOFF {
        let raw_items: Vec<Value> = match raw {
            Value::Array(arr) => arr.clone(),
            Value::String(s) => split_list_string(s, true, false)
                .into_iter()
                .map(Value::String)
                .collect(),
            _ => return Err("シーンIDかそのリストで書きます".to_owned()),
        };
        let mut ids = Vec::new();
        for elem in &raw_items {
            let Value::String(s) = elem else {
                return Err("シーンIDで書きます".to_owned());
            };
            let id = resolve_ref_id(project, ir, "scene", s)?;
            let v = Value::String(id);
            if !ids.contains(&v) {
                ids.push(v);
            }
        }
        if ids.is_empty() {
            return Err("値が空です".to_owned());
        }
        return Ok(if ids.len() == 1 && !raw.is_array() {
            ids.into_iter().next().unwrap_or(Value::Null)
        } else {
            Value::Array(ids)
        });
    }
    let coerced = match &def.kind {
        FieldType::List { item } => {
            let raw_items: Vec<Value> = match raw {
                Value::Array(arr) => arr.clone(),
                Value::String(s) => {
                    let trimmed = s.trim();
                    // 文字列全体がそのまま単一の有効な値（例：`アリス・カーター` や `SF/ファンタジー`）なら分割しない。
                    if !trimmed.contains('\n')
                        && normalize_scalar(project, ir, item, &Value::String(trimmed.to_owned()))
                            .is_ok_and(|v| check_value(item, &def.options, &v).is_none())
                        && matches!(item.as_ref(), FieldType::Ref { .. } | FieldType::Select)
                    {
                        vec![Value::String(trimmed.to_owned())]
                    } else {
                        let split_commas = matches!(
                            item.as_ref(),
                            FieldType::Ref { .. }
                                | FieldType::Select
                                | FieldType::Number
                                | FieldType::Bool
                        );
                        // 候補名や選択肢に `・` や `/` を含む場合は中黒・スラッシュで分割しない。
                        let allow_dot_slash = match item.as_ref() {
                            FieldType::Ref { target } => !project
                                .bible
                                .entries
                                .iter()
                                .filter(|e| &e.type_id == target)
                                .any(|e| {
                                    let n = entry_display_name(e);
                                    n.contains('・') || n.contains('/') || n.contains('／')
                                }),
                            FieldType::Select => !def
                                .options
                                .iter()
                                .any(|o| o.contains('・') || o.contains('/') || o.contains('／')),
                            _ => false,
                        };
                        split_list_string(s, split_commas, allow_dot_slash)
                            .into_iter()
                            .map(Value::String)
                            .collect()
                    }
                }
                other => vec![other.clone()],
            };
            let mut normalized = Vec::new();
            for elem in &raw_items {
                let v = normalize_scalar(project, ir, item, elem)?;
                if !normalized.contains(&v) {
                    normalized.push(v);
                }
            }
            if normalized.is_empty() {
                return Err("リストが空".to_owned());
            }
            Value::Array(normalized)
        }
        FieldType::Multiselect => {
            let raw_items: Vec<String> = match raw {
                Value::Array(arr) => arr
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_owned()))
                    .filter(|s| !s.is_empty())
                    .collect(),
                Value::String(s) => {
                    let trimmed = s.trim();
                    if !trimmed.contains('\n') && def.options.iter().any(|o| o == trimmed) {
                        vec![trimmed.to_owned()]
                    } else {
                        let allow_dot_slash = !def
                            .options
                            .iter()
                            .any(|o| o.contains('・') || o.contains('/') || o.contains('／'));
                        split_list_string(s, true, allow_dot_slash)
                    }
                }
                _ => return Err("選択肢のリストで書きます".to_owned()),
            };
            let mut dedup = Vec::new();
            for s in raw_items {
                let v = Value::String(s);
                if !dedup.contains(&v) {
                    dedup.push(v);
                }
            }
            if dedup.is_empty() {
                return Err("リストが空".to_owned());
            }
            Value::Array(dedup)
        }
        other => normalize_scalar(project, ir, other, raw)?,
    };
    if let Some(problem) = check_value(&def.kind, &def.options, &coerced) {
        return Err(problem);
    }
    Ok(coerced)
}

fn is_candidate_object(v: &Value) -> bool {
    v.as_object().is_some_and(|m| match m.get("fields") {
        Some(Value::Array(arr)) => arr.iter().any(|f| {
            f.get("key")
                .and_then(Value::as_str)
                .is_some_and(|k| !k.trim().is_empty())
                && f.get("value").is_some()
        }),
        Some(Value::Object(map)) => !map.is_empty(),
        _ => false,
    })
}

/// `{"candidates": { "label": ..., "fields": ... }}` のように単一オブジェクトで包まれた応答も救済する。
fn unwrap_single_candidate_wrapper(v: &Value) -> Option<Value> {
    if is_candidate_object(v) {
        return Some(v.clone());
    }
    let inner = v.as_object()?.get("candidates")?;
    is_candidate_object(inner).then(|| inner.clone())
}

/// 応答から項目候補（[`FieldCandidate`]）を読む。対象エントリの型に合わせて値を正規化・検証する。
pub fn parse_field_candidates(
    text: &str,
    project: &Project,
    ir: Option<&Ir>,
    entry_path: Option<&str>,
    allowed_keys: Option<&[String]>,
) -> (Vec<FieldCandidate>, Vec<String>) {
    let (candidates, notes, _) =
        parse_field_candidates_report(text, project, ir, entry_path, allowed_keys);
    (candidates, notes)
}

/// 項目候補のパースと、型・対象キーフィルタ前の [`ParseKind`] を返す（T6-04、D102）。
pub(super) fn parse_field_candidates_report(
    text: &str,
    project: &Project,
    ir: Option<&Ir>,
    entry_path: Option<&str>,
    allowed_keys: Option<&[String]>,
) -> (Vec<FieldCandidate>, Vec<String>, ParseKind) {
    let entry = entry_path.and_then(|p| project.bible.entries.iter().find(|e| e.path == p));
    let type_id = entry.map_or("", |e| e.type_id.as_str());
    let defs: Vec<&FieldDef> = entry
        .map(|e| editable_fields(project, &e.type_id))
        .unwrap_or_default();
    let (raw_items, mut notes, kind) =
        parse_json_items_report(text, "candidates", &unwrap_single_candidate_wrapper);
    let mut candidates = Vec::new();
    for (idx, item) in raw_items.iter().enumerate() {
        let label = item
            .get("label")
            .or_else(|| item.get("title"))
            .and_then(Value::as_str)
            .map(|s| s.lines().next().unwrap_or("").trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("案 {}", idx + 1));
        let reason = item
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        // `fields` は配列 `[{"key": "...", "value": ...}]` を正とし、ローカルモデルがオブジェクト `{k: v}` で返した場合も読む。
        let raw_pairs: Vec<(String, Value)> = match item.get("fields") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(|f| {
                    let k = f.get("key")?.as_str()?.to_owned();
                    let v = f.get("value")?.clone();
                    Some((k, v))
                })
                .collect(),
            Some(Value::Object(map)) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            _ => Vec::new(),
        };
        let mut fields: Vec<FieldCandidateItem> = Vec::new();
        for (raw_key, raw_val) in raw_pairs {
            if is_empty_value(Some(&raw_val)) {
                continue;
            }
            let Some(key) = canonical_key(&defs, &raw_key) else {
                notes.push(format!(
                    "「{label}」の {raw_key} は対象型の項目ではないので読みませんでした"
                ));
                continue;
            };
            if let Some(allowed) = allowed_keys
                && !allowed.is_empty()
                && !allowed.contains(&key)
            {
                notes.push(format!(
                    "「{label}」の {key} は指定した対象外の項目なので省きました"
                ));
                continue;
            }
            if fields.iter().any(|f| f.key == key) {
                continue;
            }
            let normalized = if key == BODY_KEY {
                match raw_val.as_str().map(|s| s.replace("\r\n", "\n")) {
                    Some(s) if !s.trim().is_empty() => Ok(Value::String(s.trim().to_owned())),
                    _ => Err("本文は文字列で書きます".to_owned()),
                }
            } else if let Some(def) = defs.iter().find(|f| f.key == key) {
                normalize_field_value(project, ir, type_id, def, &raw_val)
            } else {
                Err("型に無い項目です".to_owned())
            };
            match normalized {
                Ok(value) => fields.push(FieldCandidateItem { key, value }),
                Err(problem) => notes.push(format!(
                    "「{label}」の {key} は{problem}ため読みませんでした"
                )),
            }
        }
        if fields.is_empty() {
            notes.push(format!(
                "「{label}」には採用できる項目が無かったため省きました"
            ));
            continue;
        }
        candidates.push(FieldCandidate {
            label,
            reason,
            fields,
        });
    }
    (candidates, notes, kind)
}

/// 応答から問い返しの質問（[`EntryQuestion`]）を読む。
pub fn parse_entry_questions(
    text: &str,
    project: &Project,
    entry_path: Option<&str>,
) -> (Vec<EntryQuestion>, Vec<String>) {
    let (questions, unread, _) = parse_entry_questions_report(text, project, entry_path);
    (questions, unread)
}

/// 問い返し質問のパースと [`ParseKind`] を返す（T6-04、D102）。
pub(super) fn parse_entry_questions_report(
    text: &str,
    project: &Project,
    entry_path: Option<&str>,
) -> (Vec<EntryQuestion>, Vec<String>, ParseKind) {
    let entry = entry_path.and_then(|p| project.bible.entries.iter().find(|e| e.path == p));
    let defs: Vec<&FieldDef> = entry
        .map(|e| editable_fields(project, &e.type_id))
        .unwrap_or_default();
    parse_json_items_report(text, "questions", &|v: &Value| {
        let question = v
            .get("question")
            .or_else(|| v.get("message"))
            .or_else(|| v.get("text"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_owned();
        let intent = v
            .get("intent")
            .or_else(|| v.get("reason"))
            .or_else(|| v.get("why"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let keys = v
            .get("keys")
            .and_then(Value::as_array)
            .map(|arr| {
                let mut out = Vec::new();
                for item in arr {
                    if let Some(raw) = item.as_str()
                        && let Some(k) = canonical_key(&defs, raw)
                        && !out.contains(&k)
                    {
                        out.push(k);
                    }
                }
                out
            })
            .unwrap_or_default();
        Some(EntryQuestion {
            question,
            intent,
            keys,
        })
    })
}

/// 応答から試し掛け合いの本文を読む（コードブロックの囲みと前後の空行を除く）。
pub fn parse_dialogue(text: &str) -> Option<String> {
    let cleaned = text
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// `target_entry`（削らない保護節）と `target_related`（予算が厳しいときに削れる関連エントリ節）を組み立て、
/// 両方に含めたエントリのパス一覧（`characters`・`terms` との重複除外用）を返す。
pub(crate) fn target_entry_parts(
    project: &Project,
    target: &EntryTarget,
    diffs: Option<&[super::impact::FieldDiffItem]>,
    change_summary: Option<&str>,
    include_related: bool,
) -> Option<(String, Option<String>, BTreeSet<String>)> {
    let entry = project
        .bible
        .entries
        .iter()
        .find(|e| e.path == target.path)?;
    let type_def = project.bible.types.iter().find(|t| t.id == entry.type_id);
    let type_name = type_def.map_or(entry.type_id.as_str(), |t| t.name.as_str());
    let mut blocks = Vec::new();

    // 1. 対象エントリ全文（項目＋本文）と、現在空いている項目の一覧。
    let mut self_lines = vec![format!(
        "### {}（{}、型：{} / {}、{}）",
        entry_display_name(entry),
        entry.id,
        type_name,
        entry.type_id,
        entry.path
    )];
    let defs = editable_fields(project, &entry.type_id);
    let mut empty_keys = Vec::new();
    for def in &defs {
        match entry.fields.get(&def.key) {
            Some(v) if !is_empty_value(Some(v)) => {
                if let Some(rendered) = render_value(project, &def.kind, v) {
                    self_lines.push(format!("- {}（{}）：{rendered}", def.label, def.key));
                }
            }
            _ => empty_keys.push(format!("{}（{}）", def.label, def.key)),
        }
    }
    // 型定義に無い独自キーも残っていれば添える。
    for (k, v) in &entry.fields {
        if !matches!(k.as_str(), "id" | "name" | "status")
            && !defs.iter().any(|d| &d.key == k)
            && let Some(rendered) = render_plain(v)
        {
            self_lines.push(format!("- {k}：{rendered}"));
        }
    }
    let body_in_diffs = diffs.is_some_and(|list| list.iter().any(|d| d.key == BODY_KEY));
    if !entry.body.trim().is_empty() {
        let trimmed_body = entry.body.trim();
        // `#body` の差分が下の「設定の変更差分」に出る長い本文は三重記載を避ける（8K 予算保護）。
        if body_in_diffs && trimmed_body.chars().count() > 300 {
            self_lines.push("\n本文：（長文のため下の「設定の変更差分」を参照）".to_owned());
        } else {
            self_lines.push(format!("\n本文：\n{trimmed_body}"));
        }
    } else {
        empty_keys.push(format!("本文（{BODY_KEY}）"));
    }
    if !empty_keys.is_empty() {
        self_lines.push(format!("\n（未入力の項目：{}）", empty_keys.join("、")));
    }
    blocks.push(self_lines.join("\n"));

    // 2. 対象型の項目定義（キー・型・選択肢を常に渡す）。
    if !defs.is_empty() {
        let mut def_lines = vec![format!("### 項目定義（{type_name} / {}）", entry.type_id)];
        for def in &defs {
            let opts = if def.options.is_empty() {
                String::new()
            } else {
                format!("。選択肢：{}", def.options.join("・"))
            };
            def_lines.push(format!("- {}（{}、{}{opts}）", def.key, def.label, def.ty));
        }
        def_lines.push(format!("- {BODY_KEY}（本文、Markdown）"));
        blocks.push(def_lines.join("\n"));
    }

    // 3. 補助エントリ（関係の話者・影響修正の変更元）と掛け合い相手エントリ（保護節に含める。8K 予算保護のため要約幅に収める）。
    let mut included_paths: BTreeSet<String> = BTreeSet::from([entry.path.clone()]);
    for (role, extra_path) in &target.extra {
        if let Some(other) = project.bible.entries.iter().find(|e| e.path == *extra_path)
            && included_paths.insert(other.path.clone())
        {
            blocks.push(render_compact_related_entry(project, role, other));
        }
    }
    if let Some(partner_path) = target.partner.as_deref()
        && let Some(partner) = project
            .bible
            .entries
            .iter()
            .find(|e| e.path == partner_path)
        && included_paths.insert(partner.path.clone())
    {
        blocks.push(render_related_entry(project, "掛け合い相手", partner));
    }

    if let Some(diff_block) =
        super::impact::render_diff_block(project, entry, diffs, change_summary)
    {
        blocks.push(diff_block);
    }

    // 4. 直接関連するエントリは別節 `target_related` に分け、8K ローカル予算で超過する前に削れるようにする。
    // （`impact_scope` を併用するタスクでは `impact_scope` 側に関連設定を詳しく載せるため重複させない。）
    let mut related: Vec<(&'static str, &Entry)> = Vec::new();
    if include_related {
        for other in &project.bible.entries {
            if other.path == entry.path || included_paths.contains(&other.path) {
                continue;
            }
            if entry_references(project, other, &entry.type_id, &entry.id) {
                let role = if other.type_id == "relationship" {
                    "関係性"
                } else {
                    "関連エントリ（被参照）"
                };
                related.push((role, other));
            }
        }
        related.sort_by_key(|(role, _)| if *role == "関係性" { 0 } else { 1 });
        for (target_type, ref_id) in outgoing_refs(project, entry) {
            if let Some(other) = project
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == target_type && e.id == ref_id)
                && !included_paths.contains(&other.path)
                && !related.iter().any(|(_, e)| e.path == other.path)
            {
                related.push(("関連エントリ（参照先）", other));
            }
        }
    }
    let mut related_blocks = Vec::new();
    for (role, other) in related.into_iter().take(MAX_RELATED_ENTRIES) {
        if included_paths.insert(other.path.clone()) {
            related_blocks.push(render_related_entry(project, role, other));
        }
    }
    let related_text = (!related_blocks.is_empty())
        .then(|| format!("## 対象に関連する設定\n\n{}", related_blocks.join("\n\n")));
    let target_text = format!("## 対象エントリ\n\n{}", blocks.join("\n\n"));

    Some((target_text, related_text, included_paths))
}

/// この非キャラクターエントリが、いずれかのキャラクターまたは関係エントリの `target_related` に含まれ得るか（「AIに渡す内容」表示用）。
pub(crate) fn is_related_to_any_character(project: &Project, entry: &Entry) -> bool {
    let char_type = project.bible.character_type();
    if entry.type_id == char_type {
        return false;
    }
    project
        .bible
        .entries
        .iter()
        .filter(|e| e.type_id == char_type || e.type_id == "relationship")
        .any(|other| {
            other.path != entry.path
                && (entry_references(project, entry, &other.type_id, &other.id)
                    || entry_references(project, other, &entry.type_id, &entry.id))
        })
}

pub(super) fn outgoing_refs(project: &Project, entry: &Entry) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for def in editable_fields(project, &entry.type_id) {
        let Some(val) = entry.fields.get(&def.key) else {
            continue;
        };
        match &def.kind {
            FieldType::Ref { target } => {
                if let Some(id) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.push((target.clone(), id.to_owned()));
                }
            }
            FieldType::List { item } => {
                if let FieldType::Ref { target } = item.as_ref()
                    && let Some(arr) = val.as_array()
                {
                    for v in arr {
                        if let Some(id) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            out.push((target.clone(), id.to_owned()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn entry_references(project: &Project, entry: &Entry, target_type: &str, target_id: &str) -> bool {
    outgoing_refs(project, entry)
        .iter()
        .any(|(t, id)| t == target_type && id == target_id)
}

pub(super) fn render_plain(value: &Value) -> Option<String> {
    let text = match value {
        Value::Null => return None,
        Value::String(s) => s.trim().to_owned(),
        Value::Array(items) => items
            .iter()
            .filter_map(render_plain)
            .collect::<Vec<_>>()
            .join("、"),
        other => other.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

fn render_ref(project: &Project, target: &str, id: &str) -> String {
    let id = id.trim();
    project
        .bible
        .entries
        .iter()
        .find(|e| e.type_id == target && e.id == id)
        .map_or_else(
            || id.to_owned(),
            |e| format!("{}（{id}）", entry_display_name(e)),
        )
}

pub(super) fn render_value(project: &Project, ty: &FieldType, value: &Value) -> Option<String> {
    match ty {
        FieldType::Ref { target } => match value {
            Value::String(id) => {
                let id = id.trim();
                (!id.is_empty()).then(|| render_ref(project, target, id))
            }
            Value::Array(arr) => {
                let items: Vec<String> = arr
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(|id| render_ref(project, target, id))
                            .or_else(|| render_plain(v))
                    })
                    .collect();
                (!items.is_empty()).then(|| items.join("、"))
            }
            other => render_plain(other),
        },
        FieldType::List { item } => match item.as_ref() {
            FieldType::Ref { target } => match value {
                Value::Array(arr) => {
                    let items: Vec<String> = arr
                        .iter()
                        .filter_map(|v| {
                            v.as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(|id| render_ref(project, target, id))
                                .or_else(|| render_plain(v))
                        })
                        .collect();
                    (!items.is_empty()).then(|| items.join("、"))
                }
                other => render_plain(other),
            },
            _ => render_plain(value),
        },
        _ => render_plain(value),
    }
}

fn truncate_chars_compact(text: &str, max: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn render_compact_related_entry(project: &Project, role: &str, entry: &Entry) -> String {
    let type_name = project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .map_or(entry.type_id.as_str(), |t| t.name.as_str());
    let mut lines = vec![format!(
        "### {role}：{}（{}、{type_name}）",
        entry_display_name(entry),
        entry.id
    )];
    for def in editable_fields(project, &entry.type_id) {
        if let Some(v) = entry.fields.get(&def.key)
            && let Some(rendered) = render_value(project, &def.kind, v)
        {
            lines.push(format!(
                "- {}：{}",
                def.label,
                truncate_chars_compact(&rendered, MAX_EXTRA_FIELD_CHARS)
            ));
        }
    }
    if !entry.body.trim().is_empty() {
        lines.push(truncate_chars_compact(
            entry.body.trim(),
            MAX_EXTRA_BODY_CHARS,
        ));
    }
    lines.join("\n")
}

fn render_related_entry(project: &Project, role: &str, entry: &Entry) -> String {
    let type_name = project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .map_or(entry.type_id.as_str(), |t| t.name.as_str());
    let mut lines = vec![format!(
        "### {role}：{}（{}、{type_name}）",
        entry_display_name(entry),
        entry.id
    )];
    for def in editable_fields(project, &entry.type_id) {
        if let Some(v) = entry.fields.get(&def.key)
            && let Some(rendered) = render_value(project, &def.kind, v)
        {
            lines.push(format!("- {}：{rendered}", def.label));
        }
    }
    if !entry.body.trim().is_empty() {
        lines.push(entry.body.trim().to_owned());
    }
    lines.join("\n")
}
