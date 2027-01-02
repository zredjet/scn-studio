//! 構造化出力（JSON Schema）の共通変換と解決（Phase 6 Wave 0、T6-03、D102）。
//!
//! - [`strict_schema`]：OpenAI `strict: true` および Codex `--output-schema` 向けの変換
//!   （全 `object` に `additionalProperties: false`・全キー `required`・非必須キーの nullable 化、`anyOf` 再帰対応）。
//! - [`anthropic_schema`]：Anthropic Messages API の `output_config.format` 向けの変換
//!   （全 `object` に `additionalProperties: false`・元の `required` を維持・配列型 `type: [T, "null"]` を
//!   型固有キーワードごと `anyOf: [{...}, {"type": "null"}]` へ正規化）。
//! - [`effective_output_schema`]：接続先・呼び方・タスクから実際に送るスキーマを 1 箇所で解決する単一ソース。

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::client::OutputSchema;
use super::connection::{Connection, Provider, Via};
use super::run::output_schema;
use super::task::{AiTask, DiffScope, TaskOutput};

/// スキーマノードの `type` が指定型（単一文字列または型配列）を含むか。
fn has_schema_type(obj: &Map<String, Value>, target: &str) -> bool {
    match obj.get("type") {
        Some(Value::String(s)) => s == target,
        Some(Value::Array(arr)) => arr.iter().any(|v| v.as_str() == Some(target)),
        _ => false,
    }
}

fn has_anyof_forbidden_siblings(obj: &Map<String, Value>) -> bool {
    obj.contains_key("type")
        || obj.contains_key("properties")
        || obj.contains_key("items")
        || obj.contains_key("required")
        || obj.contains_key("additionalProperties")
        || obj.contains_key("enum")
        || obj.contains_key("const")
}

fn value_matches_schema_type(v: &Value, ty: &str) -> bool {
    match ty {
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// OpenAI `strict: true` / Codex `--output-schema` 向け strict JSON Schema へ変換する。
///
/// - すべての `object` に `additionalProperties: false` と全キーの `required` を設定し、非必須キーを nullable 化する。
/// - `properties`・`items`・`anyOf` を再帰変換する。
/// - open object（`properties` の無い `type: "object"` や `additionalProperties: true` 等）を含むときは `None` を返す。
pub fn strict_schema(schema: &Value) -> Option<Value> {
    let Value::Object(obj) = schema else {
        return Some(schema.clone());
    };
    if let Some(Value::Array(branches)) = obj.get("anyOf") {
        if branches.is_empty() || has_anyof_forbidden_siblings(obj) {
            return None;
        }
        let mut new_branches = Vec::with_capacity(branches.len());
        for b in branches {
            new_branches.push(strict_schema(b)?);
        }
        let mut out = obj.clone();
        out.insert("anyOf".to_owned(), Value::Array(new_branches));
        return Some(Value::Object(out));
    }
    let mut out = obj.clone();
    if has_schema_type(obj, "object") {
        if let Some(ap) = obj.get("additionalProperties")
            && ap != &Value::Bool(false)
        {
            return None;
        }
        let props = obj.get("properties")?.as_object()?;
        let required: BTreeSet<&str> = obj
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut new_props = Map::new();
        let mut new_required = Vec::with_capacity(props.len());
        for (key, value) in props {
            let mut child = strict_schema(value)?;
            if !required.contains(key.as_str()) {
                make_nullable(&mut child)?;
            }
            new_props.insert(key.clone(), child);
            new_required.push(Value::String(key.clone()));
        }
        out.insert("properties".to_owned(), Value::Object(new_props));
        out.insert("required".to_owned(), Value::Array(new_required));
        out.insert("additionalProperties".to_owned(), Value::Bool(false));
    }
    if has_schema_type(obj, "array")
        && let Some(items) = obj.get("items")
    {
        out.insert("items".to_owned(), strict_schema(items)?);
    }
    Some(Value::Object(out))
}

fn make_nullable(node: &mut Value) -> Option<()> {
    let obj = node.as_object_mut()?;
    if let Some(Value::Array(branches)) = obj.get_mut("anyOf") {
        let has_null = branches
            .iter()
            .any(|b| b.as_object().is_some_and(|o| has_schema_type(o, "null")));
        if !has_null {
            branches.push(json!({"type": "null"}));
        }
        return Some(());
    }
    match obj.get_mut("type") {
        Some(Value::String(s)) => {
            if s != "null" {
                let orig = s.clone();
                obj.insert("type".to_owned(), json!([orig, "null"]));
            }
        }
        Some(Value::Array(arr)) => {
            if !arr.iter().any(|v| v.as_str() == Some("null")) {
                arr.push(Value::String("null".to_owned()));
            }
        }
        _ => return None,
    }
    if let Some(Value::Array(variants)) = obj.get_mut("enum")
        && !variants.iter().any(Value::is_null)
    {
        variants.push(Value::Null);
    }
    Some(())
}

/// Anthropic Messages API `output_config.format` 向け JSON Schema へ変換する。
///
/// - すべての `object` に `additionalProperties: false` を設定し、open object は `None` で拒否する。
/// - 元の `required` を維持する（Anthropic は任意プロパティをそのまま扱える）。
/// - `type: [T, "null"]` のような nullable 型配列を、型固有キーワード（`items`・`properties`・`required`・
///   `additionalProperties`・非 `null` の `enum`）ごと非 `null` 分岐内へ巻き上げた
///   `{"anyOf": [<非null>, {"type": "null"}]}` へ正規化する（親階層に `anyOf` と `type`/`items`/`properties` を
///   同居させない）。
pub fn anthropic_schema(schema: &Value) -> Option<Value> {
    let Value::Object(obj) = schema else {
        return Some(schema.clone());
    };
    if obj.contains_key("nullable") {
        return None;
    }
    if let Some(Value::Array(branches)) = obj.get("anyOf") {
        // 空の anyOf や親階層の型固有キーワード混在を拒否し、分岐を再帰変換する。
        if branches.is_empty() || has_anyof_forbidden_siblings(obj) {
            return None;
        }
        let mut new_branches = Vec::with_capacity(branches.len());
        for b in branches {
            new_branches.push(anthropic_schema(b)?);
        }
        let mut out = Map::new();
        for (k, v) in obj {
            if k == "anyOf" {
                out.insert(k.clone(), Value::Array(new_branches.clone()));
            } else {
                out.insert(k.clone(), v.clone());
            }
        }
        return Some(Value::Object(out));
    }
    // `type` が配列（例：`["string", "null"]`・`["array", "null"]`・`["object", "null"]`）のときは
    // 型固有キーワードを非 null 分岐側へ巻き上げた `anyOf` に正規化する。
    if let Some(Value::Array(types)) = obj.get("type") {
        let mut non_null: Vec<String> = Vec::new();
        let mut has_null = false;
        for t in types {
            let s = t.as_str()?;
            if s == "null" {
                has_null = true;
            } else if !non_null.iter().any(|x| x == s) {
                non_null.push(s.to_owned());
            }
        }
        if non_null.is_empty() {
            return has_null.then(|| json!({"type": "null"}));
        }
        let mut annotations = Map::new();
        let mut branches = Vec::new();
        for ty in &non_null {
            let mut branch = Map::new();
            branch.insert("type".to_owned(), Value::String(ty.clone()));
            let mut drop_branch = false;
            for (k, v) in obj {
                match k.as_str() {
                    "type" => {}
                    "title" | "description" => {
                        annotations.insert(k.clone(), v.clone());
                    }
                    "properties" | "required" | "additionalProperties" => {
                        if ty == "object" {
                            branch.insert(k.clone(), v.clone());
                        }
                    }
                    "items" => {
                        if ty == "array" {
                            branch.insert(k.clone(), v.clone());
                        }
                    }
                    "enum" => {
                        if let Value::Array(vals) = v {
                            let filtered: Vec<Value> = vals
                                .iter()
                                .filter(|x| !x.is_null() && value_matches_schema_type(x, ty))
                                .cloned()
                                .collect();
                            if filtered.is_empty() {
                                drop_branch = true;
                            } else {
                                branch.insert(k.clone(), Value::Array(filtered));
                            }
                        }
                    }
                    _ => {
                        if non_null.len() == 1 {
                            branch.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            if !drop_branch {
                branches.push(anthropic_schema(&Value::Object(branch))?);
            }
        }
        if has_null {
            branches.push(json!({"type": "null"}));
        }
        if branches.is_empty() {
            return None;
        }
        if branches.len() == 1 {
            let mut single = branches.pop()?;
            if let Some(m) = single.as_object_mut() {
                for (k, v) in annotations {
                    m.entry(k).or_insert(v);
                }
            }
            return Some(single);
        }
        let mut out = annotations;
        out.insert("anyOf".to_owned(), Value::Array(branches));
        return Some(Value::Object(out));
    }

    let mut out = obj.clone();
    if has_schema_type(obj, "object") {
        if let Some(ap) = obj.get("additionalProperties")
            && ap != &Value::Bool(false)
        {
            return None;
        }
        let props = obj.get("properties")?.as_object()?;
        let mut new_props = Map::new();
        for (key, value) in props {
            new_props.insert(key.clone(), anthropic_schema(value)?);
        }
        out.insert("properties".to_owned(), Value::Object(new_props));
        out.insert("additionalProperties".to_owned(), Value::Bool(false));
    } else if has_schema_type(obj, "array")
        && let Some(items) = obj.get("items")
    {
        out.insert("items".to_owned(), anthropic_schema(items)?);
    }
    Some(Value::Object(out))
}

/// タスク定義（`DiffScope::Selection` 等を含む）に応じた基準 JSON Schema を返す。
pub fn output_schema_for_task(task: &AiTask) -> Option<OutputSchema> {
    if task.output == TaskOutput::Diff && matches!(task.diff_scope, Some(DiffScope::Selection)) {
        let text = || json!({"type": "string"});
        return Some(OutputSchema {
            name: "proposals".to_owned(),
            schema: json!({
                "type": "object",
                "properties": {
                    "proposals": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "line": {"type": "string", "enum": ["selection"]},
                                "before": text(),
                                "after": text(),
                                "reason": text(),
                            },
                            "required": ["line", "before", "after"],
                        },
                    },
                },
                "required": ["proposals"],
            }),
        });
    }
    output_schema(task.output)
}

/// 接続先・呼び方・出力形式に対して、実際に送る構造化出力スキーマを解決する単一ソース。
///
/// - OpenAI 互換 API：`strict_schema` で変換したスキーマ（`client.rs` は 400/422 時に元スキーマへ降格可能）。
/// - Anthropic API：`anthropic_schema` で変換したスキーマ。
/// - Codex CLI：`strict_schema` で変換したスキーマ。
/// - AGY CLI：基準スキーマ。
/// - Claude Code CLI：非対応（`None`）。
pub fn effective_output_schema_for_raw(
    conn: &Connection,
    raw: &OutputSchema,
) -> Option<OutputSchema> {
    if !conn.structured_output || !conn.supports_structured_output() {
        return None;
    }
    let converted = match conn.via {
        Via::Api => match conn.provider {
            Provider::OpenaiCompatible => strict_schema(&raw.schema)?,
            Provider::Anthropic => anthropic_schema(&raw.schema)?,
        },
        Via::ClaudeCode => return None,
        Via::Codex => strict_schema(&raw.schema)?,
        Via::Agy => raw.schema.clone(),
    };
    Some(OutputSchema {
        name: raw.name.clone(),
        schema: converted,
    })
}

/// 接続先と出力種別から、実際に送る構造化出力スキーマを解決する。
pub fn effective_output_schema_for_output(
    conn: &Connection,
    output: TaskOutput,
) -> Option<OutputSchema> {
    let raw = output_schema(output)?;
    effective_output_schema_for_raw(conn, &raw)
}

/// 接続先とタスク全体（`DiffScope` を含む）から、実際に送る構造化出力スキーマを解決する。
pub fn effective_output_schema(conn: &Connection, task: &AiTask) -> Option<OutputSchema> {
    let raw = output_schema_for_task(task)?;
    effective_output_schema_for_raw(conn, &raw)
}
