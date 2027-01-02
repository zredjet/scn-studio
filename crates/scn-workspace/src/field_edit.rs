//! 企画書・設定 DB の項目下書きデータ型と純粋適用プラン（T4-4・T4-5、T8-12 / D107）。
//!
//! LLM の JSON パースやスキーマ定義とは切り離し、`workspace` が AI 実行層へ依存せずに
//! 項目書込・提案変換・重複検査を行えるようにする。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::scaffold::CONCEPT_TEMPLATE;
use scn_lang::bible::{EditError, body_of, front_fields, set_body, set_field};
use scn_lang::internal::sema::{Resolution, resolve_character_in};
use scn_lang::project::{FieldDef, Project};
use scn_lang::provenance::BODY_KEY;

/// 企画書の下書き（読めた項目と本文）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptDraft {
    /// フロントマターの項目（`logline`・`theme`・`tone`・`volume`・`main_characters`・`endings`）。
    pub values: BTreeMap<String, Value>,
    /// 本文（Markdown）。
    pub body: Option<String>,
}

/// 値のある項目への案（項目の単位。人が採用する。T4-4）。本文は `key` が [`BODY_KEY`]。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldProposal {
    pub file: String,
    pub key: String,
    pub current: Value,
    pub proposed: Value,
}

/// 企画書の下書きで読む項目の順。
pub const CONCEPT_KEYS: [&str; 6] = [
    "logline",
    "theme",
    "tone",
    "volume",
    "main_characters",
    "endings",
];

/// 空いている値か（無い、`null`、空の文字列、空のリスト・対応表）。
pub fn is_empty_value(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        Some(Value::Object(map)) => map.is_empty(),
        Some(_) => false,
    }
}

/// 本文が空か、ひな形（`scn new` の `concept.md`）のままか（改行の種類は比べない）。
fn template_body(body: &str) -> bool {
    let body = body.replace("\r\n", "\n");
    let body = body.trim();
    body.is_empty() || body == body_of(CONCEPT_TEMPLATE).trim()
}

/// 下書きを書いた内容（書いた項目と、値のある項目への提案）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldsPlan {
    pub text: String,
    /// 書いた項目（キー。本文は [`BODY_KEY`]）。
    pub written: Vec<String>,
    pub proposals: Vec<FieldProposal>,
    /// 書けなかった項目の理由。
    pub notes: Vec<String>,
}

/// 企画書（今の内容。無ければ `None`）に下書きを書いた内容（T4-4）。読めない企画書なら `Err`。
pub fn plan_concept_write(
    file: &str,
    current: Option<&str>,
    draft: &ConceptDraft,
) -> Result<FieldsPlan, String> {
    plan_fields(
        file,
        current.unwrap_or(CONCEPT_TEMPLATE),
        &CONCEPT_KEYS.map(str::to_owned),
        &draft.values,
        draft.body.as_deref(),
        template_body,
        false,
    )
}

/// 企画書の下書きを自動書き込みせず、全項目を人が確認・採用する案（`proposals`）へ変換する（T6-04、D102）。
pub fn plan_concept_proposals(
    file: &str,
    current: Option<&str>,
    draft: &ConceptDraft,
) -> Result<FieldsPlan, String> {
    plan_fields(
        file,
        current.unwrap_or(CONCEPT_TEMPLATE),
        &CONCEPT_KEYS.map(str::to_owned),
        &draft.values,
        draft.body.as_deref(),
        template_body,
        true,
    )
}

/// 文書（企画書かエントリ）に、項目（`keys` の順）と本文の下書きを書いた内容。
fn plan_fields(
    file: &str,
    text: &str,
    keys: &[String],
    values: &BTreeMap<String, Value>,
    body: Option<&str>,
    body_writable: fn(&str) -> bool,
    propose_all: bool,
) -> Result<FieldsPlan, String> {
    let mut text = text.to_owned();
    let fields =
        front_fields(&text).map_err(|e| format!("{file} のフロントマターを読めません：{e}"))?;
    let mut plan = FieldsPlan {
        text: String::new(),
        written: Vec::new(),
        proposals: Vec::new(),
        notes: Vec::new(),
    };
    for key in keys {
        let Some(value) = values.get(key) else {
            continue;
        };
        let now = fields.get(key);
        if !propose_all && is_empty_value(now) {
            match set_field(&text, key, value) {
                Ok(next) => {
                    text = next;
                    plan.written.push(key.clone());
                }
                Err(e) => plan.notes.push(edit_note(file, key, &e)),
            }
        } else if now != Some(value) {
            plan.proposals.push(FieldProposal {
                file: file.to_owned(),
                key: key.clone(),
                current: now.cloned().unwrap_or(Value::Null),
                proposed: value.clone(),
            });
        }
    }
    if let Some(body) = body {
        let now = body_of(&text);
        if !propose_all && body_writable(now) {
            text = set_body(&text, body);
            plan.written.push(BODY_KEY.to_owned());
        } else if now.trim() != body.trim() {
            plan.proposals.push(FieldProposal {
                file: file.to_owned(),
                key: BODY_KEY.to_owned(),
                current: Value::String(now.to_owned()),
                proposed: Value::String(body.to_owned()),
            });
        }
    }
    plan.text = text;
    Ok(plan)
}

fn edit_note(file: &str, key: &str, e: &EditError) -> String {
    format!("{file} の {key} に書けませんでした（{e}）。ソース表示で直します")
}

/// 型の項目一覧（`id`・`name`・`status` を除く）。
pub fn type_fields<'a>(project: &'a Project, type_id: &str) -> Vec<&'a FieldDef> {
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

/// 設定の下書きの 1 つのエントリ（読めたもの）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryDraft {
    #[serde(rename = "type")]
    pub type_id: String,
    pub id: String,
    pub name: String,
    /// 型の項目（型に合う値だけ）。
    pub fields: BTreeMap<String, Value>,
    pub body: Option<String>,
}

/// 設定の下書き（T4-5）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntriesDraft {
    pub entries: Vec<EntryDraft>,
}

/// 新しいキャラクターの ID・名前・呼び名が、今あるキャラクターの ID・名前・呼び名と重なるか。
pub fn character_overlap(project: &Project, draft: &EntryDraft) -> Option<String> {
    if draft.type_id != project.bible.character_type() {
        return None;
    }
    let mut names = vec![draft.id.clone(), draft.name.clone()];
    if let Some(Value::Array(aliases)) = draft.fields.get("aliases") {
        names.extend(aliases.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    names.into_iter().find(|name| {
        !matches!(
            resolve_character_in(&project.characters, name),
            Resolution::NotFound
        )
    })
}

/// 今あるエントリに書く内容（T4-5）：型の項目（型の定義の順）と `name`、空の本文。
pub fn plan_entry_write(
    project: &Project,
    file: &str,
    text: &str,
    draft: &EntryDraft,
) -> Result<FieldsPlan, String> {
    let mut keys = vec!["name".to_owned()];
    keys.extend(
        type_fields(project, &draft.type_id)
            .into_iter()
            .map(|f| f.key.clone()),
    );
    let mut values = draft.fields.clone();
    values.insert("name".to_owned(), Value::String(draft.name.clone()));
    plan_fields(
        file,
        text,
        &keys,
        &values,
        draft.body.as_deref(),
        |body| body.trim().is_empty(),
        false,
    )
}

/// 今あるエントリの下書きを自動書き込みせず、全項目を人が確認・採用する案（`proposals`）へ変換する（T6-04、D102）。
pub fn plan_entry_proposals(
    project: &Project,
    file: &str,
    text: &str,
    draft: &EntryDraft,
) -> Result<FieldsPlan, String> {
    let mut keys = vec!["name".to_owned()];
    keys.extend(
        type_fields(project, &draft.type_id)
            .into_iter()
            .map(|f| f.key.clone()),
    );
    let mut values = draft.fields.clone();
    values.insert("name".to_owned(), Value::String(draft.name.clone()));
    plan_fields(
        file,
        text,
        &keys,
        &values,
        draft.body.as_deref(),
        |body| body.trim().is_empty(),
        true,
    )
}

/// 新しいエントリの内容（T4-5）：`id`・`name`・`status: ai-draft`・項目（型の定義の順）・本文。
pub fn new_entry_text(
    project: &Project,
    draft: &EntryDraft,
) -> Result<(String, Vec<String>), String> {
    let mut text = format!("---\nid: {}\n---\n", draft.id);
    let mut written = Vec::new();
    let put = |text: &mut String, key: &str, value: &Value| -> Result<(), String> {
        *text = set_field(text, key, value).map_err(|e| format!("{key}：{e}"))?;
        Ok(())
    };
    put(&mut text, "name", &Value::String(draft.name.clone()))?;
    written.push("name".to_owned());
    put(&mut text, "status", &json!("ai-draft"))?;
    for def in type_fields(project, &draft.type_id) {
        if let Some(value) = draft.fields.get(&def.key) {
            put(&mut text, &def.key, value)?;
            written.push(def.key.clone());
        }
    }
    if let Some(body) = &draft.body {
        text = set_body(&text, body);
        written.push(BODY_KEY.to_owned());
    }
    Ok((text, written))
}
