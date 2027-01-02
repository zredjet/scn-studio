//! 作品専用 MCP サーバー（`scn mcp`。T5-16、D101、X5）。
//!
//! 外部の重い MCP クレートを増やさず、stdio 上の JSON-RPC 2.0（MCP 2025-03-26 / 2024-11-05 互換）を
//! 自己完結で実装する。すべての読み取り・書き込みツールは `scn-lang`・`scn-workspace` の既存検証とパス境界保護を通す。

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use scn_lang::bible::entry_usage;
use scn_lang::check::check;
use scn_lang::comments::read_comments;
use scn_lang::index::build_index;
use scn_lang::line_id::{LineIdGenerator, assign_line_ids};
use scn_lang::overview::build_overview;
use scn_lang::playthrough::stage2;
use scn_lang::project::{Project, ensure_inside_root, load_project, write_source};
use scn_lang::provenance::{
    AI, BODY_KEY, Record, append_provenance, is_field_file, now as provenance_now,
    record_field_provenance, record_line_provenance,
};
use scn_lang::relations::build_relation_graph;
use scn_lang::search::story_search_ranges;
use scn_lang::{LineIndex, Severity, analyze, analyze_with_chapters};
use scn_workspace::impact_scope::{
    FieldDiffItem, compute_impact_scope_with_sources, read_impact_sources,
};
use scn_workspace::workspace::{EntryEdit, Workspace};

/// 1 行の JSON-RPC 入力サイズ上限（16 MiB）。
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
/// 既定の対応プロトコルバージョン。
pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
/// `search_story` の既定・最大件数。
const DEFAULT_SEARCH_LIMIT: usize = 50;
const MAX_SEARCH_LIMIT: usize = 500;

/// 作品フォルダに対する stdio MCP サーバー。
pub struct McpServer {
    root: PathBuf,
    read_only: bool,
}

#[derive(Debug, Serialize)]
struct SearchHit {
    file: String,
    line: usize,
    column: usize,
    text: String,
}

impl McpServer {
    pub fn new(root: PathBuf, read_only: bool) -> Self {
        Self { root, read_only }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// stdio ループを実行する（EOF まで 1 行ずつ JSON-RPC リクエストを処理する）。
    pub fn serve<R: BufRead, W: Write>(&self, mut reader: R, mut writer: W) -> io::Result<()> {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = read_bounded_line(&mut reader, &mut buf, MAX_LINE_BYTES)?;
            if n == 0 {
                break;
            }
            if buf.len() > MAX_LINE_BYTES {
                let err = jsonrpc_error(
                    Value::Null,
                    -32600,
                    "リクエストが上限サイズ（16 MiB）を超えました",
                );
                writeln!(writer, "{err}")?;
                writer.flush()?;
                continue;
            }
            let line = match std::str::from_utf8(&buf) {
                Ok(s) => s.trim(),
                Err(_) => {
                    let err = jsonrpc_error(Value::Null, -32700, "UTF-8 として読めません");
                    writeln!(writer, "{err}")?;
                    writer.flush()?;
                    continue;
                }
            };
            if line.is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_line(line) {
                writeln!(writer, "{reply}")?;
                writer.flush()?;
            }
        }
        Ok(())
    }

    /// 1 行の JSON-RPC メッセージ（単一またはバッチ配列）を処理し、応答文字列（通知のみなら `None`）を返す。
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let req: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    -32700,
                    &format!("JSON を読めません：{e}"),
                ));
            }
        };
        if let Value::Array(items) = req {
            if items.is_empty() {
                return Some(jsonrpc_error(
                    Value::Null,
                    -32600,
                    "空の JSON-RPC バッチは受け付けられません",
                ));
            }
            let responses: Vec<Value> = items
                .iter()
                .filter_map(|item| self.handle_one_value(item))
                .collect();
            if responses.is_empty() {
                return None;
            }
            return serde_json::to_string(&Value::Array(responses)).ok();
        }
        self.handle_one_value(&req)
            .and_then(|v| serde_json::to_string(&v).ok())
    }

    fn handle_one_value(&self, req: &Value) -> Option<Value> {
        let Some(obj) = req.as_object() else {
            return Some(jsonrpc_error_value(
                Value::Null,
                -32600,
                "JSON-RPC オブジェクトを指定してください",
            ));
        };
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            let id = obj
                .get("id")
                .filter(|v| is_valid_jsonrpc_id(v))
                .cloned()
                .unwrap_or(Value::Null);
            return Some(jsonrpc_error_value(
                id,
                -32600,
                "jsonrpc は \"2.0\" にしてください",
            ));
        }
        let raw_id = obj.get("id");
        if let Some(id_val) = raw_id
            && !is_valid_jsonrpc_id(id_val)
        {
            return Some(jsonrpc_error_value(
                Value::Null,
                -32600,
                "JSON-RPC の id は文字列または整数にしてください",
            ));
        }
        let id = raw_id.cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            // クライアントからの JSON-RPC レスポンス（result / error のみ）は静かに無視する。
            if obj.contains_key("result") || obj.contains_key("error") {
                return None;
            }
            return Some(jsonrpc_error_value(
                id.unwrap_or(Value::Null),
                -32600,
                "method がありません",
            ));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        // JSON-RPC 通知（`id` 無し）のみ応答を返さない。`id` 付きリクエストは必ず応答する。
        let id = id?;

        let response = match method {
            "initialize" => self.handle_initialize(&params),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions(self.read_only) })),
            "tools/call" => self.handle_tool_call(&params),
            "resources/list" => Ok(json!({ "resources": resource_definitions() })),
            "resources/read" => self.handle_resource_read(&params),
            _ => Err((-32601, format!("未対応のメソッドです：{method}"))),
        };

        Some(match response {
            Ok(result) => jsonrpc_ok_value(id, result),
            Err((code, message)) => jsonrpc_error_value(id, code, &message),
        })
    }

    fn handle_initialize(&self, params: &Value) -> Result<Value, (i64, String)> {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or(MCP_PROTOCOL_VERSION);
        let protocol_version = match requested {
            "2024-11-05" | "2025-03-26" | "2025-06-18" => requested,
            _ => MCP_PROTOCOL_VERSION,
        };
        Ok(json!({
            "protocolVersion": protocol_version,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false }
            },
            "serverInfo": {
                "name": "scn-studio",
                "version": env!("CARGO_PKG_VERSION")
            }
        }))
    }

    fn handle_tool_call(&self, params: &Value) -> Result<Value, (i64, String)> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Err((-32602, "params.name が必要です".to_owned()));
        };
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !args.is_object() {
            return Err((
                -32602,
                "params.arguments は JSON オブジェクトにしてください".to_owned(),
            ));
        }

        if is_write_tool(name) && self.read_only {
            return Ok(tool_error(
                "この MCP サーバーは --read-only（読み取り専用）で起動しているため更新ツールを実行できません",
            ));
        }

        let outcome: Result<Value, ToolCallError> = match name {
            "project_summary" => self.tool_project_summary().map_err(ToolCallError::Exec),
            "check" => self.tool_check(&args).map_err(ToolCallError::Exec),
            "entry_usage" => self.tool_entry_usage(&args).map_err(ToolCallError::Exec),
            "entry_impact_scope" => self
                .tool_entry_impact_scope(&args)
                .map_err(ToolCallError::Exec),
            "project_overview" => self.tool_project_overview().map_err(ToolCallError::Exec),
            "relation_graph" => self.tool_relation_graph().map_err(ToolCallError::Exec),
            "list_entries" => self.tool_list_entries(&args).map_err(ToolCallError::Exec),
            "read_entry" => self.tool_read_entry(&args).map_err(ToolCallError::Exec),
            "search_story" => self.tool_search_story(&args).map_err(ToolCallError::Exec),
            "set_entry_field" => self.tool_set_entry_field(&args),
            "create_entry" => self.tool_create_entry(&args),
            "assign_line_ids" => self.tool_assign_line_ids(&args),
            "record_provenance" => self.tool_record_provenance(&args),
            _ => return Err((-32601, format!("未知のツールです：{name}"))),
        };

        match outcome {
            Ok(payload) => Ok(tool_ok(payload)),
            Err(ToolCallError::InvalidParams(msg)) => Err((-32602, msg)),
            Err(ToolCallError::Exec(msg)) => Ok(tool_error(&msg)),
            Err(ToolCallError::ExecStructured { message, payload }) => {
                Ok(tool_error_with_payload(&message, payload))
            }
        }
    }

    fn handle_resource_read(&self, params: &Value) -> Result<Value, (i64, String)> {
        let Some(uri) = params.get("uri").and_then(Value::as_str) else {
            return Err((-32602, "params.uri が必要です".to_owned()));
        };
        let (mime, text) = match uri {
            "scn://project/summary" => {
                let payload = self.tool_project_summary().map_err(|e| (-32000, e))?;
                let text =
                    serde_json::to_string_pretty(&payload).map_err(|e| (-32000, e.to_string()))?;
                ("application/json", text)
            }
            "scn://project/concept" => (
                "text/markdown",
                read_optional_project_file(&self.root, "concept.md").map_err(|e| (-32000, e))?,
            ),
            "scn://project/style" => (
                "text/markdown",
                read_optional_project_file(&self.root, "style.md").map_err(|e| (-32000, e))?,
            ),
            "scn://project/variables" => (
                "text/yaml",
                read_optional_project_file(&self.root, "variables.yaml")
                    .map_err(|e| (-32000, e))?,
            ),
            "scn://project/comments" => {
                let data = read_comments(&self.root);
                let text =
                    serde_json::to_string_pretty(&data).map_err(|e| (-32000, e.to_string()))?;
                ("application/json", text)
            }
            _ => return Err((-32602, format!("未知のリソース URI です：{uri}"))),
        };
        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": mime,
                "text": text
            }]
        }))
    }

    fn load(&self) -> Result<Project, String> {
        load_project(&self.root).map_err(|e| e.to_string())
    }

    fn tool_project_summary(&self) -> Result<Value, String> {
        let project = self.load()?;
        let ir = analyze(&project);
        let index = build_index(&project, &ir);
        let diags = check(&project, &ir, &index);
        let mut errors = 0usize;
        let mut warnings = 0usize;
        let mut infos = 0usize;
        for d in ir.diagnostics.iter().chain(diags.iter()) {
            match d.severity {
                "error" => errors += 1,
                "warning" => warnings += 1,
                _ => infos += 1,
            }
        }
        let scenes: Vec<Value> = ir
            .scenes
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "title": s.title,
                    "file": s.file,
                    "route": s.meta.route,
                    "status": s.meta.status,
                })
            })
            .collect();
        Ok(json!({
            "title": project.settings.title,
            "start_scene": project.settings.start_scene,
            "chapters": project.files.iter().map(|f| &f.path).collect::<Vec<_>>(),
            "scene_count": ir.scenes.len(),
            "character_count": project.characters.len(),
            "entry_count": project.bible.entries.len(),
            "variable_count": project.variables.len(),
            "diagnostics": {
                "error": errors,
                "warning": warnings,
                "info": infos
            },
            "scenes": scenes,
        }))
    }

    fn tool_check(&self, args: &Value) -> Result<Value, String> {
        let stage = args.get("stage").and_then(Value::as_u64).unwrap_or(1);
        if stage != 1 && stage != 2 {
            return Err("stage は 1 または 2 を指定してください".to_owned());
        }
        let project = self.load()?;
        let ir = analyze(&project);
        let index = build_index(&project, &ir);
        let mut diagnostics = ir.diagnostics.clone();
        diagnostics.extend(check(&project, &ir, &index));
        let mut out = json!({
            "stage": stage,
            "diagnostics": diagnostics,
        });
        if stage == 2 {
            let p2 = stage2(&project, &ir);
            if let Some(obj) = out.as_object_mut() {
                obj.insert(
                    "stage2".to_owned(),
                    serde_json::to_value(&p2).map_err(|e| e.to_string())?,
                );
            }
        }
        Ok(out)
    }

    fn tool_entry_usage(&self, args: &Value) -> Result<Value, String> {
        let path = normalize_rel(required_str(args, "path")?);
        let project = self.load()?;
        let ir = analyze(&project);
        let index = build_index(&project, &ir);
        let usage = entry_usage(&project, &ir, &index, &path)
            .ok_or_else(|| format!("設定DBのエントリが見つかりません：{path}"))?;
        serde_json::to_value(usage).map_err(|e| e.to_string())
    }

    fn tool_entry_impact_scope(&self, args: &Value) -> Result<Value, String> {
        let path = normalize_rel(required_str(args, "path")?);
        let diffs: Vec<FieldDiffItem> = match args.get("diffs") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("diffs の形式が正しくありません：{e}"))?,
        };
        let project = self.load()?;
        let ir = analyze(&project);
        let sources = read_impact_sources(&self.root);
        let scope = compute_impact_scope_with_sources(&project, &ir, &sources, &path, diffs)?;
        serde_json::to_value(scope).map_err(|e| e.to_string())
    }

    fn tool_project_overview(&self) -> Result<Value, String> {
        let project = self.load()?;
        let (ir, chapters) = analyze_with_chapters(&project);
        let overview = build_overview(&project, &ir, &chapters, Some(&self.root));
        serde_json::to_value(overview).map_err(|e| e.to_string())
    }

    fn tool_relation_graph(&self) -> Result<Value, String> {
        let project = self.load()?;
        let ir = analyze(&project);
        let index = build_index(&project, &ir);
        let graph = build_relation_graph(&project, &ir, &index, &self.root);
        serde_json::to_value(graph).map_err(|e| e.to_string())
    }

    fn tool_list_entries(&self, args: &Value) -> Result<Value, String> {
        let filter_type = args
            .get("type_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let project = self.load()?;
        let types: Vec<Value> = project
            .bible
            .types
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "name": t.name,
                    "builtin": t.builtin,
                    "fields": t.fields.iter().map(|f| json!({
                        "key": f.key,
                        "label": f.label,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let entries: Vec<Value> = project
            .bible
            .entries
            .iter()
            .filter(|e| filter_type.is_none_or(|t| e.type_id == t))
            .map(|e| {
                json!({
                    "path": e.path,
                    "type_id": e.type_id,
                    "id": e.id,
                    "name": e.fields.get("name").and_then(Value::as_str).unwrap_or(&e.id),
                })
            })
            .collect();
        Ok(json!({
            "character_type": project.bible.character_type(),
            "types": types,
            "entries": entries,
        }))
    }

    fn tool_read_entry(&self, args: &Value) -> Result<Value, String> {
        let rel = normalize_rel(required_str(args, "path")?);
        if !is_field_file(&rel) {
            return Err(format!(
                "読めるパスは concept.md・bible/entries/<型>/<ID>.md・ideas/*.md・plot/*.md です：{rel}"
            ));
        }
        let full = self.root.join(&rel);
        ensure_inside_root(&self.root, &full).map_err(|e| e.to_string())?;
        let text = fs::read_to_string(&full).map_err(|e| format!("{rel} を読めません：{e}"))?;
        let project = self.load()?;
        let entry = project.bible.entries.iter().find(|e| e.path == rel);
        Ok(json!({
            "path": rel,
            "text": text,
            "entry": entry.map(|e| json!({
                "type_id": e.type_id,
                "id": e.id,
                "fields": e.fields,
                "body": e.body,
            })),
        }))
    }

    fn tool_search_story(&self, args: &Value) -> Result<Value, String> {
        let query = required_str(args, "query")?;
        if query.is_empty() {
            return Err("query に空文字は指定できません".to_owned());
        }
        let body_only = args
            .get("body_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(MAX_SEARCH_LIMIT))
            .unwrap_or(DEFAULT_SEARCH_LIMIT)
            .clamp(1, MAX_SEARCH_LIMIT);

        let project = self.load()?;
        let ranges = body_only.then(|| story_search_ranges(&project));
        let mut hits = Vec::new();
        let mut truncated = false;

        for file in &project.files {
            let line_idx = LineIndex::new(&file.text);
            let allowed = ranges.as_ref().and_then(|r| r.get(&file.path));
            let mut offset = 0usize;
            while let Some(slice) = file.text.get(offset..) {
                let Some(pos) = slice.find(query) else {
                    break;
                };
                let abs = offset + pos;
                let end = abs + query.len();
                let in_scope = match allowed {
                    Some(sr) => sr.text.iter().any(|&(s, e)| abs >= s && end <= e),
                    None => true,
                };
                if in_scope {
                    if hits.len() >= limit {
                        truncated = true;
                        break;
                    }
                    let (line, column) = line_idx.line_col(abs);
                    let line_text = file
                        .text
                        .lines()
                        .nth(line.saturating_sub(1))
                        .unwrap_or("")
                        .to_owned();
                    hits.push(SearchHit {
                        file: file.path.clone(),
                        line,
                        column,
                        text: line_text,
                    });
                }
                offset = abs + query.chars().next().map_or(1, char::len_utf8);
            }
            if truncated {
                break;
            }
        }

        Ok(json!({
            "query": query,
            "body_only": body_only,
            "hits": hits,
            "truncated": truncated,
        }))
    }

    fn tool_set_entry_field(&self, args: &Value) -> Result<Value, ToolCallError> {
        let rel = normalize_rel(required_str(args, "path").map_err(ToolCallError::InvalidParams)?);
        let key = required_str(args, "key").map_err(ToolCallError::InvalidParams)?;
        let value = args
            .get("value")
            .ok_or_else(|| ToolCallError::InvalidParams("value が必要です".to_owned()))?;
        let seen_arg = optional_strict_str(args, "seen")?;
        let prov = optional_provenance_pair(args)?;
        if prov.is_some() {
            scn_lang::provenance::validate_field_key(key)
                .map_err(|e| ToolCallError::InvalidParams(e.to_string()))?;
        }
        if !scn_lang::provenance::is_field_file(&rel) {
            return Err(ToolCallError::Exec(format!(
                "更新できるファイルは concept.md・bible/entries/<型>/<ID>.md・ideas/*.md・plot/*.md です：{rel}"
            )));
        }
        let full = self.root.join(&rel);
        ensure_inside_root(&self.root, &full).map_err(|e| ToolCallError::Exec(e.to_string()))?;
        ensure_expected_subtree(&self.root, &rel, &full).map_err(ToolCallError::Exec)?;

        let mut ws = Workspace::open(&self.root).map_err(|e| ToolCallError::Exec(e.to_string()))?;
        let current = fs::read_to_string(&full)
            .map_err(|e| ToolCallError::Exec(format!("{rel} を読めません：{e}")))?;
        let seen = seen_arg.unwrap_or(&current);

        let edit = if key == BODY_KEY {
            let body = value.as_str().ok_or_else(|| {
                ToolCallError::InvalidParams("#body の value は文字列にしてください".to_owned())
            })?;
            ws.set_entry_body_as_agent(&rel, body, seen)
                .map_err(|e| ToolCallError::Exec(e.to_string()))?
        } else {
            ws.set_entry_field_as_agent(&rel, key, value, seen)
                .map_err(|e| ToolCallError::Exec(e.to_string()))?
        };

        let mut provenance_recorded = false;
        match &edit {
            EntryEdit::Saved { text } => {
                if text != &current
                    && let Some((task, model)) = prov
                {
                    record_field_provenance(&self.root, &rel, &[key.to_owned()], AI, task, model)
                        .map_err(|e| ToolCallError::Exec(e.to_string()))?;
                    provenance_recorded = true;
                }
            }
            EntryEdit::Conflict { .. } => {
                return Err(ToolCallError::ExecStructured {
                    message: format!("{rel} は外部で変更されていたため保存を中止しました（競合）"),
                    payload: json!({
                        "path": rel,
                        "key": key,
                        "edit": edit,
                        "provenance_recorded": false,
                    }),
                });
            }
            EntryEdit::Unsupported { message } => {
                return Err(ToolCallError::ExecStructured {
                    message: message.clone(),
                    payload: json!({
                        "path": rel,
                        "key": key,
                        "edit": edit,
                        "provenance_recorded": false,
                    }),
                });
            }
        }

        let ir = analyze(ws.project());
        let error_count = ir
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error.as_str())
            .count();

        Ok(json!({
            "path": rel,
            "key": key,
            "edit": edit,
            "provenance_recorded": provenance_recorded,
            "error_count": error_count,
        }))
    }

    fn tool_create_entry(&self, args: &Value) -> Result<Value, ToolCallError> {
        let type_id = required_str(args, "type_id").map_err(ToolCallError::InvalidParams)?;
        let id = required_str(args, "id").map_err(ToolCallError::InvalidParams)?;
        let name = required_str(args, "name").map_err(ToolCallError::InvalidParams)?;
        let mut ws = Workspace::open(&self.root).map_err(|e| ToolCallError::Exec(e.to_string()))?;
        let path = ws
            .create_entry(type_id, id, name)
            .map_err(|e| ToolCallError::Exec(e.to_string()))?;
        Ok(json!({
            "path": path,
            "type_id": type_id,
            "id": id,
            "name": name,
        }))
    }

    fn tool_assign_line_ids(&self, args: &Value) -> Result<Value, ToolCallError> {
        let check_only = optional_strict_bool(args, "check_only")?.unwrap_or(false);
        let prov = optional_provenance_pair(args)?;
        let project = self.load().map_err(ToolCallError::Exec)?;
        // `scn fmt` と同じく、`project.toml` が壊れていれば台詞括弧を正しく読めないため拒否する。
        if project.has_reading_errors() {
            return Err(ToolCallError::Exec(
                "project.toml の format_version か [dialogue] にエラーがあるため行IDを付けられません"
                    .to_owned(),
            ));
        }
        let originals: std::collections::BTreeMap<&str, &str> = project
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.text.as_str()))
            .collect();
        let mut generator = LineIdGenerator::new();
        let results = assign_line_ids(&project, &mut generator);

        // 書き込み前に story/ 配下であること・同一実体ファイルへの重複エイリアスが無いことを事前検証する。
        let story_root = self.root.join("story");
        if !check_only {
            let mut canonical_targets = std::collections::BTreeSet::new();
            for result in &results {
                if result.assigned.is_empty() {
                    continue;
                }
                let full = self.root.join(&result.path);
                ensure_inside_root(&self.root, &full)
                    .map_err(|e| ToolCallError::Exec(e.to_string()))?;
                ensure_inside_root(&story_root, &full).map_err(|_| {
                    ToolCallError::Exec(format!(
                        "{} の実体が story/ フォルダ外を指しているため行IDを付けられません",
                        result.path
                    ))
                })?;
                let canon = fs::canonicalize(&full).map_err(|e| {
                    ToolCallError::Exec(format!("{} の実体を解決できません：{e}", result.path))
                })?;
                if !canonical_targets.insert(canon) {
                    return Err(ToolCallError::Exec(format!(
                        "{} が別の章と同じ実体ファイルを指しているため行IDの付与を中止しました",
                        result.path
                    )));
                }
            }
        }

        let mut assigned_ids = Vec::new();
        let mut changed_files = Vec::new();
        let mut committed_ids: Vec<String> = Vec::new();
        let mut write_failure: Option<String> = None;

        for result in &results {
            if result.assigned.is_empty() {
                continue;
            }
            if !check_only {
                let full = self.root.join(&result.path);
                // 読み取り後に他プロセス・エディタが書き換えていれば上書きせず競合として止める。
                let current_disk = match fs::read_to_string(&full) {
                    Ok(s) => s,
                    Err(e) => {
                        write_failure = Some(format!("{} を読めません：{e}", result.path));
                        break;
                    }
                };
                if originals
                    .get(result.path.as_str())
                    .is_some_and(|orig| *orig != current_disk)
                {
                    write_failure = Some(format!(
                        "{} は処理中に外部で変更されたため上書きを中止しました",
                        result.path
                    ));
                    break;
                }
                if let Err(e) = write_source(&self.root, &result.path, &result.text) {
                    write_failure = Some(e.to_string());
                    break;
                }
            }
            changed_files.push(result.path.clone());
            for a in &result.assigned {
                committed_ids.push(a.id.clone());
                assigned_ids.push(json!({
                    "file": result.path,
                    "id": a.id,
                    "offset": a.offset,
                }));
            }
        }

        // 途中で失敗しても、すでにディスクへ書き終えた内容の出自は必ず記録する（`scn fmt` と同じ）。
        let mut provenance_recorded = 0usize;
        let mut provenance_error: Option<String> = None;
        if !check_only
            && !committed_ids.is_empty()
            && let Some((task, model)) = prov
        {
            let at = provenance_now();
            let records: Vec<Record> = committed_ids
                .iter()
                .map(|id| Record {
                    line: id.clone(),
                    origin: AI.to_owned(),
                    task: task.to_owned(),
                    model: model.to_owned(),
                    at: at.clone(),
                    ..Record::default()
                })
                .collect();
            match append_provenance(&self.root, &records) {
                Ok(()) => provenance_recorded = records.len(),
                Err(e) => provenance_error = Some(e.to_string()),
            }
        }

        if let Some(err) = write_failure {
            return Err(ToolCallError::ExecStructured {
                message: err,
                payload: json!({
                    "check_only": check_only,
                    "partial": true,
                    "changed_files": changed_files,
                    "assigned_count": assigned_ids.len(),
                    "assigned": assigned_ids,
                    "provenance_recorded": provenance_recorded,
                    "provenance_error": provenance_error,
                }),
            });
        }
        if let Some(err) = provenance_error {
            return Err(ToolCallError::ExecStructured {
                message: format!("行IDは書き込みましたが、出自の記録に失敗しました：{err}"),
                payload: json!({
                    "check_only": check_only,
                    "changed_files": changed_files,
                    "assigned_count": assigned_ids.len(),
                    "assigned": assigned_ids,
                    "provenance_recorded": provenance_recorded,
                }),
            });
        }

        Ok(json!({
            "check_only": check_only,
            "changed_files": changed_files,
            "assigned_count": assigned_ids.len(),
            "assigned": assigned_ids,
            "provenance_recorded": provenance_recorded,
        }))
    }

    fn tool_record_provenance(&self, args: &Value) -> Result<Value, ToolCallError> {
        let origin = optional_strict_str(args, "origin")?.unwrap_or(AI);
        if origin.trim() == scn_lang::provenance::HUMAN {
            return Err(ToolCallError::Exec(
                "MCP ツールからは origin: \"human\" を記録できません（ai または ai-edited を指定してください）"
                    .to_owned(),
            ));
        }
        let task = optional_strict_str(args, "task")?.unwrap_or("");
        let model = optional_strict_str(args, "model")?.unwrap_or("");

        let file = optional_strict_str(args, "file")?
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let keys = string_array_arg(args, "keys").map_err(ToolCallError::InvalidParams)?;
        let lines = string_array_arg(args, "lines").map_err(ToolCallError::InvalidParams)?;

        let records = match (file, !keys.is_empty(), !lines.is_empty()) {
            (Some(file), true, false) => {
                record_field_provenance(&self.root, file, &keys, origin, task, model)
                    .map_err(|e| ToolCallError::Exec(e.to_string()))?
            }
            (None, false, true) => record_line_provenance(&self.root, &lines, origin, task, model)
                .map_err(|e| ToolCallError::Exec(e.to_string()))?,
            _ => {
                return Err(ToolCallError::InvalidParams(
                    "file と keys の組、または lines のどちらか一方を指定してください".to_owned(),
                ));
            }
        };

        Ok(json!({
            "recorded": records.len(),
            "records": records,
        }))
    }
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<usize> {
    let mut total = 0usize;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if out.len() <= max_bytes {
                let keep = take.min(max_bytes + 1 - out.len());
                if let Some(slice) = chunk.get(..keep) {
                    out.extend_from_slice(slice);
                }
            }
            reader.consume(take);
            total += take;
            return Ok(total);
        }
        let len = chunk.len();
        if out.len() <= max_bytes {
            let keep = len.min(max_bytes + 1 - out.len());
            if let Some(slice) = chunk.get(..keep) {
                out.extend_from_slice(slice);
            }
        }
        reader.consume(len);
        total += len;
    }
}

fn normalize_rel(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_owned()
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("引数 {key}（文字列）が必要です"))
}

fn string_array_arg(args: &Value, key: &str) -> Result<Vec<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{key} の要素は文字列にしてください"))
            })
            .collect(),
        _ => Err(format!("{key} は文字列配列にしてください")),
    }
}

fn read_optional_project_file(root: &Path, rel: &str) -> Result<String, String> {
    let full = root.join(rel);
    ensure_inside_root(root, &full).map_err(|e| e.to_string())?;
    match fs::read_to_string(&full) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{rel} を読めません：{e}")),
    }
}

enum ToolCallError {
    InvalidParams(String),
    Exec(String),
    ExecStructured { message: String, payload: Value },
}

fn is_valid_jsonrpc_id(v: &Value) -> bool {
    match v {
        Value::String(_) => true,
        Value::Number(n) => n.is_i64() || n.is_u64(),
        _ => false,
    }
}

fn optional_strict_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ToolCallError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(ToolCallError::InvalidParams(format!(
            "引数 {key} は文字列にしてください"
        ))),
    }
}

fn optional_strict_bool(args: &Value, key: &str) -> Result<Option<bool>, ToolCallError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(ToolCallError::InvalidParams(format!(
            "引数 {key} は真偽値（true / false）にしてください"
        ))),
    }
}

fn optional_provenance_pair(args: &Value) -> Result<Option<(&str, &str)>, ToolCallError> {
    let raw_task = optional_strict_str(args, "provenance_task")?;
    let raw_model = optional_strict_str(args, "provenance_model")?;
    let task = raw_task.map(str::trim).filter(|s| !s.is_empty());
    let model = raw_model.map(str::trim).filter(|s| !s.is_empty());
    match (raw_task.is_some(), raw_model.is_some(), task, model) {
        (false, false, _, _) => Ok(None),
        (_, _, Some(t), Some(m)) => Ok(Some((t, m))),
        _ => Err(ToolCallError::InvalidParams(
            "provenance_task と provenance_model は両方とも空でない文字列で指定してください"
                .to_owned(),
        )),
    }
}

fn ensure_expected_subtree(root: &Path, rel: &str, full: &Path) -> Result<(), String> {
    if rel == "concept.md" {
        let canon =
            fs::canonicalize(full).map_err(|e| format!("{rel} の実体を確認できません：{e}"))?;
        let expected = fs::canonicalize(root)
            .map_err(|e| format!("作品フォルダを確認できません：{e}"))?
            .join("concept.md");
        if canon != expected {
            return Err(format!(
                "{rel} が別ファイルへのリンクのため更新を中止しました"
            ));
        }
        return Ok(());
    }
    let subtree = if rel.starts_with("bible/entries/") {
        root.join("bible/entries")
    } else if rel.starts_with("ideas/") {
        root.join("ideas")
    } else if rel.starts_with("plot/") {
        root.join("plot")
    } else {
        return Err(format!("対象外のパスです：{rel}"));
    };
    ensure_inside_root(&subtree, full)
        .map_err(|_| format!("{rel} の実体が所定のフォルダ外を指しているため更新を中止しました"))
}

fn jsonrpc_ok_value(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error_value(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> String {
    serde_json::to_string(&jsonrpc_error_value(id, code, message)).unwrap_or_else(|_| {
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32603,\"message\":\"serialize error\"}}"
            .to_owned()
    })
}

fn tool_ok(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload,
        "isError": false
    })
}

fn tool_error_with_payload(message: &str, payload: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "structuredContent": payload,
        "isError": true
    })
}

fn tool_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true
    })
}

fn is_write_tool(name: &str) -> bool {
    matches!(
        name,
        "set_entry_field" | "create_entry" | "assign_line_ids" | "record_provenance"
    )
}

fn tool_definitions(read_only: bool) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "project_summary",
            "description": "作品フォルダの概要（作品名・章・シーン一覧・件数・段階1診断数）を返す",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "check",
            "description": "作品を検証する（stage=1 は構文・参照・構造・伏線、stage=2 は自動巡回と表記検査も含む）",
            "inputSchema": {
                "type": "object",
                "properties": { "stage": { "type": "integer", "enum": [1, 2], "default": 1 } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "entry_usage",
            "description": "設定DBエントリ（bible/entries/...）の逆引き（登場シーン・台詞数・参照・紐づく変数）を返す",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "entry_impact_scope",
            "description": "設定DBエントリの変更影響範囲（登場・言及シーン・関連ルートあらすじ・関連エントリ・変数）を返す",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "diffs": { "type": "array", "items": { "type": "object" } }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "project_overview",
            "description": "俯瞰ダッシュボード（章×キャラ出番マトリクス・伏線タイムライン・ルート別変数推移）を返す",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "relation_graph",
            "description": "キャラクター相関図（キャラクターノード・関係／参照／共演エッジ）を返す",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "list_entries",
            "description": "設定DBの型とエントリ一覧を返す（type_id で絞り込み可）",
            "inputSchema": {
                "type": "object",
                "properties": { "type_id": { "type": "string" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "read_entry",
            "description": "設定DBエントリや企画書・メモ・あらすじの生テキストと構造化項目を返す",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "search_story",
            "description": "story/ 配下の .scn ファイルを横断検索する（body_only=true で台詞・地の文に限定）",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "body_only": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 50 }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        }),
    ];

    if !read_only {
        tools.extend([
            json!({
                "name": "set_entry_field",
                "description": "設定DBエントリの1項目（または本文 #body）を安全に更新する（YAML 検証・seen 競合検出・任意の出自記録つき）",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "key": { "type": "string" },
                        "value": {},
                        "seen": { "type": "string" },
                        "provenance_task": { "type": "string" },
                        "provenance_model": { "type": "string" }
                    },
                    "required": ["path", "key", "value"],
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "create_entry",
                "description": "設定DBエントリを新しく作成する（ID・型検証つき）",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "type_id": { "type": "string" },
                        "id": { "type": "string" },
                        "name": { "type": "string" }
                    },
                    "required": ["type_id", "id", "name"],
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "assign_line_ids",
                "description": "行IDの無い本文行へ行IDを付与する（scn fmt 相当。provenance_task/model 指定で出自も記録）",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "check_only": { "type": "boolean", "default": false },
                        "provenance_task": { "type": "string" },
                        "provenance_model": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "record_provenance",
                "description": "設定DB・企画書項目（file + keys）または行ID（lines）の出自を ai/provenance.jsonl へ追記する",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "file": { "type": "string" },
                        "keys": { "type": "array", "items": { "type": "string" } },
                        "lines": { "type": "array", "items": { "type": "string" } },
                        "origin": { "type": "string", "enum": ["ai", "ai-edited", "human"], "default": "ai" },
                        "task": { "type": "string" },
                        "model": { "type": "string" }
                    },
                    "required": ["task", "model"],
                    "additionalProperties": false
                }
            }),
        ]);
    }
    tools
}

fn resource_definitions() -> Vec<Value> {
    vec![
        json!({
            "uri": "scn://project/summary",
            "name": "作品概要",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "scn://project/concept",
            "name": "企画書 (concept.md)",
            "mimeType": "text/markdown"
        }),
        json!({
            "uri": "scn://project/style",
            "name": "文体見本 (style.md)",
            "mimeType": "text/markdown"
        }),
        json!({
            "uri": "scn://project/variables",
            "name": "変数宣言 (variables.yaml)",
            "mimeType": "text/yaml"
        }),
        json!({
            "uri": "scn://project/comments",
            "name": "行コメント (notes/comments.yaml)",
            "mimeType": "application/json"
        }),
    ]
}
