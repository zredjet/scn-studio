//! 出自の記録（T3-4、D065）：`ai/provenance.jsonl`（AIが書いた行の出自。1行に1つのJSON）を読み、書き足し、
//! 行IDごとの今の出自（いちばん後ろの記録）を求める（`docs/spec/project-files.md` の9節、`docs/design.md` の
//! 「出力の扱いと出自の記録」）。
//!
//! - 書き足すときは、今の内容の後ろに行を足すだけで、ほかの行は1バイトも変えない（終わりに改行が無ければ足す。
//!   改行は今のファイルにそろえる）。
//! - 読めない行（JSON でない、`line`・`origin` が無い）は読み飛ばして、行の番号と理由を返す。
//! - 人が AI の行を直したかは、保存の前後の本文を、行IDごとの文字（台詞・地の文・選択肢の行の範囲）で比べて
//!   決める（アプリの保存。外部のエディタの変更は、誰が直したか分からないので数えない）。
//! - 記録のない行は人が書いた行とみなす（`human` の記録は書かなくてよい）。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::ParseOptions;
use crate::ast::{LineIdSlot, Stmt};
use crate::bible::{body_of, front_fields};
use crate::csv::csv_table;
use crate::diag::Span;
use crate::ir::{Ir, Op};
use crate::project::{Project, ProjectError, write_source};
use crate::syntax::parse;

/// 出自の記録の置き場所。
pub const PROVENANCE_FILE: &str = "ai/provenance.jsonl";

/// AIが書いた。
pub const AI: &str = "ai";
/// AIが書いたものを人が直した。
pub const AI_EDITED: &str = "ai-edited";
/// 人が書いた。
pub const HUMAN: &str = "human";

/// 項目の記録の、フロントマターの後ろの本文の項目（T4-3。`#` で始まるキーはフロントマターのキーと重複しない）。
pub const BODY_KEY: &str = "#body";

/// 記録の1行。本文の行の記録（`line`）か、企画書と設定DBのエントリの項目の記録（`file` と `key`。T4-3）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// 行ID（`^` を除く）。項目の記録では空。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line: String,
    /// 項目の記録の、作品フォルダからのパス（`concept.md`、`bible/entries/<型>/<ID>.md`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 項目の記録の、フロントマターのキー（本文は [`BODY_KEY`]）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// `ai`・`ai-edited`・`human`。
    pub origin: String,
    /// AIタスクの名前か、`external:<エージェント名>`。
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub model: String,
    /// 日時（ISO 8601、時差つき）。
    #[serde(default)]
    pub at: String,
    /// 実制作ファイル（`i18n/*.yaml`・`notes/comments.yaml`）採用時の内容フィンガープリント（T6-11・T6-12）。
    /// 外部エディタによる手直しを検知し、AI 生成訳の自動上書きから人手修正を守るために使う。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_hash: Option<String>,
}

/// 実制作ファイル（翻訳・行メモ）の内容フィンガープリントを計算する（128-bit 2 系列 FNV-1a）。
pub fn production_value_hash(text: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x9e37_79b9_7f4a_7c15;
    let bytes = text.as_bytes();
    for &b in &(bytes.len() as u64).to_le_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(b);
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
    }
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(b.wrapping_add(0x3d));
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h1:016x}{h2:016x}")
}

/// 実制作ファイルの最新出自レコードと現行ディスク値から実効出自を判定する。
/// `origin == "ai"` でも現行テキストの `value_hash` が一致しない（外部エディタで人が修正した／ハッシュ未記録の旧記録）場合は
/// `ai-edited` 相当として保護する。
pub fn effective_production_origin(
    record: Option<&Record>,
    current_text: &str,
) -> Option<&'static str> {
    let rec = record?;
    match rec.origin.as_str() {
        AI => match rec.value_hash.as_deref() {
            Some(expected) if expected == production_value_hash(current_text) => Some(AI),
            _ => Some(AI_EDITED),
        },
        AI_EDITED => Some(AI_EDITED),
        HUMAN => Some(HUMAN),
        _ => None,
    }
}

/// 読んだ記録。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Provenance {
    pub records: Vec<Record>,
    /// 読めなかった行（1から数えた行の番号と、理由）。
    pub problems: Vec<(usize, String)>,
}

impl Record {
    /// 項目の記録のファイルとキー（行の記録なら `None`）。
    pub fn field(&self) -> Option<(&str, &str)> {
        match (&self.file, &self.key) {
            (Some(file), Some(key)) if self.line.is_empty() => Some((file, key)),
            _ => None,
        }
    }
}

impl Provenance {
    /// 行IDごとの今の出自（いちばん後ろの記録）。
    pub fn latest(&self) -> BTreeMap<&str, &Record> {
        let mut out = BTreeMap::new();
        for record in self.records.iter().filter(|r| !r.line.is_empty()) {
            out.insert(record.line.as_str(), record);
        }
        out
    }

    /// 項目（ファイルとキー）ごとの今の出自（いちばん後ろの記録。T4-3）。
    pub fn latest_fields(&self) -> BTreeMap<(&str, &str), &Record> {
        let mut out = BTreeMap::new();
        for record in &self.records {
            if let Some(field) = record.field() {
                out.insert(field, record);
            }
        }
        out
    }
}

/// 記録を読む（無ければ空）。作品フォルダ外や内部シンボリックリンクは拒否する。
pub fn read_provenance(root: &Path) -> Result<Provenance, ProjectError> {
    let path = crate::comments::ensure_no_symlink_components(root, PROVENANCE_FILE)?;
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Provenance::default()),
        Err(source) => return Err(ProjectError::Io { path, source }),
    };
    Ok(parse_provenance(&text))
}

/// 記録の内容を読む。
pub fn parse_provenance(text: &str) -> Provenance {
    let mut out = Provenance::default();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Record>(line) {
            Ok(record) if readable(&record) => out.records.push(record),
            Ok(_) => out.problems.push((
                i + 1,
                "origin と、line か file と key の組（どちらか一方）が要ります".to_owned(),
            )),
            Err(e) => out.problems.push((i + 1, e.to_string())),
        }
    }
    out
}

/// 読める記録か：`origin` があり、行IDか、ファイルとキーの組のどちらか一方だけがある。
fn readable(record: &Record) -> bool {
    let line = !record.line.is_empty();
    let field =
        matches!((&record.file, &record.key), (Some(f), Some(k)) if !f.is_empty() && !k.is_empty());
    let partial = record.file.is_some() || record.key.is_some();
    !record.origin.is_empty() && (line != field) && (field || !partial)
}

const PROVENANCE_LOCK_FILE: &str = "ai/.provenance.lock";

/// 複数プロセス（`scn provenance` / `scn mcp` / Tauri アプリ）からの同時追記で記録を失わないための
/// アドバイザリロックファイルガード。
struct ProvenanceLock {
    path: PathBuf,
}

impl Drop for ProvenanceLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn acquire_provenance_lock(root: &Path) -> Result<ProvenanceLock, ProjectError> {
    let lock_path = crate::comments::ensure_no_symlink_parents(root, PROVENANCE_LOCK_FILE)?;
    if let Some(dir) = lock_path.parent() {
        crate::project::ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    // フォルダを作った後にも検証する（作る前の検証は、まだ無いフォルダを許す）。
    let lock_path = crate::comments::ensure_no_symlink_parents(root, PROVENANCE_LOCK_FILE)?;
    crate::comments::create_lock_file(
        &lock_path,
        "出自の記録（ai/provenance.jsonl）への同時書き込みロック待ちがタイムアウトしました",
    )?;
    Ok(ProvenanceLock { path: lock_path })
}

/// 記録を書き足す（今の内容の後ろに足すだけ）。`ai/` が無ければ作る。
/// 複数プロセスからの同時追記でも取りこぼしが起きないようロックで直列化する。
pub fn append_provenance(root: &Path, records: &[Record]) -> Result<(), ProjectError> {
    if records.is_empty() {
        return Ok(());
    }
    // 記録のファイルの検証は、ほかのスレッドやプロセスが置き換えている途中に当たらないよう、ロックを取得してから行う。
    let _lock = acquire_provenance_lock(root)?;
    let path = crate::comments::ensure_no_symlink_components(root, PROVENANCE_FILE)?;
    let current = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => return Err(ProjectError::Io { path, source }),
    };
    let nl = if current.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut text = current;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(nl);
    }
    for record in records {
        let line =
            serde_json::to_string(record).map_err(|e| ProjectError::Refused(e.to_string()))?;
        text.push_str(&line);
        text.push_str(nl);
    }
    if let Some(dir) = path.parent() {
        crate::project::ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    crate::comments::ensure_no_symlink_components(root, PROVENANCE_FILE)?;
    write_source(root, PROVENANCE_FILE, &text)
}

/// `.scn` の正規の行ID形式（`[0-9a-z]{4,12}`）か検証して `^` なしの文字列を返す。
fn normalize_scn_line_id(raw: &str) -> Result<String, ProjectError> {
    let trimmed = raw.trim();
    let bare = trimmed.strip_prefix('^').unwrap_or(trimmed);
    if !(4..=12).contains(&bare.len())
        || !bare
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err(ProjectError::Refused(format!(
            "行IDの形が正しくありません（半角英小文字と数字 4〜12 文字）：{raw}"
        )));
    }
    Ok(bare.to_owned())
}

fn collect_ir_line_ids(ops: &[Op], out: &mut std::collections::BTreeSet<String>) {
    for op in ops {
        match op {
            Op::Say {
                line_id: Some(id), ..
            }
            | Op::Narrate {
                line_id: Some(id), ..
            } => {
                out.insert(id.clone());
            }
            Op::Choice {
                line_id, options, ..
            } => {
                if let Some(id) = line_id {
                    out.insert(id.clone());
                }
                for opt in options {
                    if let Some(id) = &opt.line_id {
                        out.insert(id.clone());
                    }
                    collect_ir_line_ids(&opt.body, out);
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    collect_ir_line_ids(&branch.body, out);
                }
                if let Some(body) = else_body {
                    collect_ir_line_ids(body, out);
                }
            }
            _ => {}
        }
    }
}

/// 項目キーの形式を検証する（空白や制御文字を拒否）。
#[doc(hidden)]
pub fn validate_field_key(raw_key: &str) -> Result<&str, ProjectError> {
    let key = raw_key.trim();
    if key.is_empty() || key.chars().any(char::is_control) || key.contains([' ', '\t', '\n', '\r'])
    {
        return Err(ProjectError::Refused(format!(
            "項目キーの形が正しくありません：{raw_key}"
        )));
    }
    Ok(key)
}

/// 外部エージェント等が書いた設定DB・企画書・メモ・あらすじ項目の出自を検証のうえ追記する（T5-16、D101、Y7）。
pub fn record_field_provenance(
    root: &Path,
    file: &str,
    keys: &[String],
    origin: &str,
    task: &str,
    model: &str,
) -> Result<Vec<Record>, ProjectError> {
    let norm_origin = origin.trim();
    if !matches!(norm_origin, AI | AI_EDITED | HUMAN) {
        return Err(ProjectError::Refused(format!(
            "origin は {AI}・{AI_EDITED}・{HUMAN} のいずれかを指定してください：{origin}"
        )));
    }
    let norm_task = task.trim();
    let norm_model = model.trim();
    if norm_origin != HUMAN && (norm_task.is_empty() || norm_model.is_empty()) {
        return Err(ProjectError::Refused(
            "ai / ai-edited の記録には task と model の両方が要ります".to_owned(),
        ));
    }
    let norm_file = file
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_owned();
    if !is_field_file(&norm_file) {
        return Err(ProjectError::Refused(format!(
            "項目の出自を記録できるファイルは concept.md・bible/entries/<型>/<ID>.md・ideas/*.md・plot/*.md です：{file}"
        )));
    }
    let full = root.join(&norm_file);
    crate::project::ensure_inside_root(root, &full)?;
    if !full.is_file() {
        return Err(ProjectError::Refused(format!(
            "対象のファイルが見つかりません：{norm_file}"
        )));
    }
    let file_text = fs::read_to_string(&full).map_err(|source| ProjectError::Io {
        path: full.clone(),
        source,
    })?;
    let fields = front_fields(&file_text).ok();
    if keys.is_empty() {
        return Err(ProjectError::Refused(
            "記録する項目キー（例：want、#body）を1つ以上指定してください".to_owned(),
        ));
    }
    let at = now();
    let mut records = Vec::with_capacity(keys.len());
    for raw_key in keys {
        let key = validate_field_key(raw_key)?;
        if key != BODY_KEY {
            let exists = fields.as_ref().is_some_and(|map| map.contains_key(key));
            if !exists {
                return Err(ProjectError::Refused(format!(
                    "{norm_file} に項目キー「{key}」が見つかりません"
                )));
            }
        }
        records.push(Record {
            line: String::new(),
            file: Some(norm_file.clone()),
            key: Some(key.to_owned()),
            origin: norm_origin.to_owned(),
            task: norm_task.to_owned(),
            model: norm_model.to_owned(),
            at: at.clone(),
            value_hash: None,
        });
    }
    append_provenance(root, &records)?;
    Ok(records)
}

/// 行ID群の出自を実在検証のうえ `ai/provenance.jsonl` へ追記する（MCP ツール向け。T5-16）。
pub fn record_line_provenance(
    root: &Path,
    lines: &[String],
    origin: &str,
    task: &str,
    model: &str,
) -> Result<Vec<Record>, ProjectError> {
    let norm_origin = origin.trim();
    if !matches!(norm_origin, AI | AI_EDITED | HUMAN) {
        return Err(ProjectError::Refused(format!(
            "origin は {AI}・{AI_EDITED}・{HUMAN} のいずれかを指定してください：{origin}"
        )));
    }
    let norm_task = task.trim();
    let norm_model = model.trim();
    if norm_origin != HUMAN && (norm_task.is_empty() || norm_model.is_empty()) {
        return Err(ProjectError::Refused(
            "ai / ai-edited の記録には task と model の両方が要ります".to_owned(),
        ));
    }
    if lines.is_empty() {
        return Err(ProjectError::Refused(
            "記録する行IDを1つ以上指定してください".to_owned(),
        ));
    }
    let project = crate::load_project(root)?;
    let ir = crate::analyze(&project);
    let mut existing_ids = std::collections::BTreeSet::new();
    for scene in &ir.scenes {
        collect_ir_line_ids(&scene.ops, &mut existing_ids);
    }
    let at = now();
    let mut records = Vec::with_capacity(lines.len());
    for raw in lines {
        let id = normalize_scn_line_id(raw)?;
        if !existing_ids.contains(&id) {
            return Err(ProjectError::Refused(format!(
                "作品本文に行ID ^{id} が見つかりません"
            )));
        }
        records.push(Record {
            line: id,
            file: None,
            key: None,
            origin: norm_origin.to_owned(),
            task: norm_task.to_owned(),
            model: norm_model.to_owned(),
            at: at.clone(),
            value_hash: None,
        });
    }
    append_provenance(root, &records)?;
    Ok(records)
}

/// 1970-01-01T00:00:00Z からの秒を、ISO 8601 の日時（協定世界時、`Z`）にする。
pub fn iso8601_utc(secs: u64) -> String {
    let days = secs / 86_400;
    let rest = secs % 86_400;
    // 日数から年月日（Howard Hinnant の civil_from_days）。
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// 今の日時（ISO 8601、協定世界時）。
pub fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    iso8601_utc(secs)
}

/// 本文の、行IDのある行（行IDと、台詞・地の文・`@選択` の行・選択肢の行の範囲）。文書の順。
pub fn id_lines(text: &str, options: &ParseOptions) -> Vec<(String, Span)> {
    fn put(out: &mut Vec<(String, Span)>, slot: &LineIdSlot, span: Span) {
        if let LineIdSlot::Valid(id) = slot {
            out.push((id.value.clone(), span));
        }
    }
    fn walk(stmts: &[Stmt], out: &mut Vec<(String, Span)>) {
        for stmt in stmts {
            match stmt {
                Stmt::Dialogue(d) => put(out, &d.line_id, d.span),
                Stmt::Narration(n) => put(out, &n.line_id, n.span),
                Stmt::Choice(c) => {
                    put(out, &c.line_id, c.span);
                    for option in &c.options {
                        put(out, &option.line_id, option.span);
                        walk(&option.body, out);
                    }
                }
                Stmt::If(block) => {
                    for branch in &block.branches {
                        walk(&branch.body, out);
                    }
                    if let Some(e) = &block.else_branch {
                        walk(&e.body, out);
                    }
                }
                Stmt::Break(_) | Stmt::Directive(_) | Stmt::Jump(_) | Stmt::Raw(_) => {}
            }
        }
    }
    let parsed = parse(text, options);
    let mut out = Vec::new();
    for scene in &parsed.chapter.scenes {
        walk(&scene.body, &mut out);
    }
    out
}

/// 比べるための行の文字：行ごとに、行頭と行末の半角空白・タブ（字下げ、整形用）を除き、行IDを除く。
fn comparable(raw: &str, id: &str) -> String {
    let suffix = format!("^{id}");
    raw.lines()
        .map(|line| {
            let line = line.trim_matches([' ', '\t', '\r']);
            line.strip_suffix(suffix.as_str())
                .unwrap_or(line)
                .trim_end_matches([' ', '\t'])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 本文の、行IDごとの文字（台詞・地の文・`@選択` の行・選択肢の行の範囲。比べるために、字下げと行IDを除く）。
pub fn line_texts(text: &str, options: &ParseOptions) -> BTreeMap<String, String> {
    id_lines(text, options)
        .into_iter()
        .map(|(id, span)| {
            let line = comparable(text.get(span.start..span.end).unwrap_or_default(), &id);
            (id, line)
        })
        .collect()
}

// ---- AI の行の一覧（`scn provenance`、アプリの「出力」） ----

/// AI の行の一覧の1行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProvenanceRow {
    /// 行ID（項目の行では空）。
    pub id: String,
    pub file: String,
    /// 項目（フロントマターのキーか [`BODY_KEY`]。本文の行では空。T4-3）。
    pub key: String,
    pub span: Span,
    /// シーンID（と題名）。
    pub scene: String,
    pub origin: String,
    pub task: String,
    pub model: String,
    pub at: String,
    /// 行の文字（行IDを除く。字下げの半角空白とタブも除く）。
    pub text: String,
}

/// 一覧の数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ProvenanceCounts {
    /// 本文の、行IDのある行。
    pub lines: usize,
    pub ai: usize,
    pub ai_edited: usize,
}

/// 本文にある行のうち、今の出自が `ai` か `ai-edited` の行（ファイルとその中の順）。
pub fn provenance_rows(
    project: &Project,
    ir: &Ir,
    provenance: &Provenance,
) -> (Vec<ProvenanceRow>, ProvenanceCounts) {
    let latest = provenance.latest();
    let options = project.parse_options();
    let mut rows = Vec::new();
    let mut counts = ProvenanceCounts::default();
    for file in &project.files {
        for (id, span) in id_lines(&file.text, &options) {
            counts.lines += 1;
            let Some(record) = latest.get(id.as_str()) else {
                continue;
            };
            match record.origin.as_str() {
                AI => counts.ai += 1,
                AI_EDITED => counts.ai_edited += 1,
                _ => continue,
            }
            let scene = ir
                .scenes
                .iter()
                .filter(|s| s.file == file.path && s.span.start <= span.start)
                .max_by_key(|s| s.span.start)
                .map(|s| {
                    if s.title.is_empty() {
                        s.id.clone()
                    } else {
                        format!("{} {}", s.id, s.title)
                    }
                })
                .unwrap_or_default();
            let raw = file.text.get(span.start..span.end).unwrap_or_default();
            let suffix = format!("^{id}");
            // 行IDと、行末の半角空白・タブを除く（全角空白は本文の一部なので残す）。
            let text = raw
                .trim_end_matches([' ', '\t', '\r', '\n'])
                .strip_suffix(suffix.as_str())
                .unwrap_or(raw)
                .trim_end_matches([' ', '\t', '\r', '\n'])
                .trim_start_matches([' ', '\t'])
                .to_owned();
            rows.push(ProvenanceRow {
                id,
                file: file.path.clone(),
                key: String::new(),
                span,
                scene,
                origin: record.origin.clone(),
                task: record.task.clone(),
                model: record.model.clone(),
                at: record.at.clone(),
                text,
            });
        }
    }
    (rows, counts)
}

/// 一覧の列の見出し。
pub const PROVENANCE_COLUMNS: [&str; 9] = [
    "行ID",
    "ファイル",
    "項目",
    "シーン",
    "出自",
    "タスク",
    "モデル",
    "日時",
    "本文",
];

/// 一覧の CSV（UTF-8 の BOM 付き、CRLF。台本と同じ形）。
pub fn provenance_csv(rows: &[ProvenanceRow]) -> String {
    let table: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                r.id.clone(),
                r.file.clone(),
                r.key.clone(),
                r.scene.clone(),
                r.origin.clone(),
                r.task.clone(),
                r.model.clone(),
                r.at.clone(),
                r.text.clone(),
            ]
        })
        .collect();
    csv_table(&PROVENANCE_COLUMNS, &table)
}

/// 項目の記録を持てるファイル（企画書と設定DBのエントリ。T4-3。アイデアメモ。T4-29。あらすじ。T4-36）。
/// ※ Markdown フロントマター／本文編集および MCP エントリ編集の許可境界を兼ねるため、YAML 系の実制作ファイルは含めない。
pub fn is_field_file(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    let safe = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.contains('\\');
    match parts.as_slice() {
        ["concept.md"] => true,
        ["bible", "entries", type_id, name] => safe(type_id) && safe(name) && name.ends_with(".md"),
        // アイデアメモ（ネタ出しで足したメモの本文。T4-29）。
        ["ideas", name] => safe(name) && name.ends_with(".md"),
        // あらすじ（AI の下書きの本文。T4-36）。
        ["plot", name] => safe(name) && name.ends_with(".md"),
        _ => false,
    }
}

/// 実制作ファイル（行コメント `notes/comments.yaml` と多言語翻訳 `i18n/<lang>.yaml`）か判定する（T6-11・T6-12、D105）。
/// Markdown 用の [`is_field_file`] とは分離して管理する。
pub fn is_production_file(file: &str) -> bool {
    if file == crate::comments::COMMENTS_FILE {
        return true;
    }
    let parts: Vec<&str> = file.split('/').collect();
    match parts.as_slice() {
        [dir, name] if *dir == crate::i18n::I18N_DIR => name
            .strip_suffix(".yaml")
            .is_some_and(crate::i18n::is_valid_lang),
        _ => false,
    }
}

/// 実制作 YAML ファイルを 1 回だけ解析して `key -> 表示文字列` のマップを返す（O(N) 化）。
fn parse_production_file_values(file: &str, text: &str) -> Option<BTreeMap<String, String>> {
    if file == crate::comments::COMMENTS_FILE {
        let map = crate::comments::parse_comments(text).ok()?;
        return Some(
            map.into_iter()
                .filter_map(|(k, comment)| {
                    let trimmed = comment.text.trim();
                    (!trimmed.is_empty()).then(|| (k, trimmed.to_owned()))
                })
                .collect(),
        );
    }
    let lang = file
        .strip_prefix(&format!("{}/", crate::i18n::I18N_DIR))?
        .strip_suffix(".yaml")?;
    if !crate::i18n::is_valid_lang(lang) {
        return None;
    }
    let map = crate::i18n::parse_translations(lang, text).ok()?;
    Some(
        map.into_iter()
            .filter_map(|(k, value)| {
                let trimmed = value.trim();
                (!trimmed.is_empty()).then_some((k, value))
            })
            .collect(),
    )
}

/// 出自記録ファイル（`ai/provenance.jsonl`）が書き込み可能でシンボリックリンクでないことを事前に確認する（T6-11・T6-12、D105）。
pub fn preflight_provenance_writable(root: &Path) -> Result<(), ProjectError> {
    let full = crate::comments::ensure_no_symlink_components(root, PROVENANCE_FILE)?;
    if let Ok(meta) = fs::metadata(&full)
        && meta.permissions().readonly()
    {
        return Err(ProjectError::Write {
            path: full,
            source: io::Error::new(
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため書き込めません",
            ),
        });
    }
    if let Some(parent) = full.parent()
        && let Ok(meta) = fs::metadata(parent)
        && meta.permissions().readonly()
    {
        return Err(ProjectError::Write {
            path: parent.to_owned(),
            source: io::Error::new(
                io::ErrorKind::PermissionDenied,
                "ai/ フォルダが読み取り専用のため出自を記録できません",
            ),
        });
    }
    Ok(())
}

/// 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）のうち、今の出自が `ai` か `ai-edited` の項目一覧と件数（T6-11・T6-12、D105）。
/// ファイル単位で 1 度だけ YAML を解析し、外部手直しされた AI 項目は `ai-edited` として計上する。
pub fn provenance_production_rows(
    root: &Path,
    provenance: &Provenance,
) -> (Vec<ProvenanceRow>, FieldCounts) {
    let mut rows = Vec::new();
    let mut counts = FieldCounts::default();
    let mut parsed_files: BTreeMap<&str, Option<BTreeMap<String, String>>> = BTreeMap::new();
    for ((file, key), record) in provenance.latest_fields() {
        if !is_production_file(file) || !matches!(record.origin.as_str(), AI | AI_EDITED) {
            continue;
        }
        let values = parsed_files.entry(file).or_insert_with(|| {
            let full = crate::comments::ensure_no_symlink_components(root, file).ok()?;
            let text = fs::read_to_string(&full).ok()?;
            parse_production_file_values(file, &text)
        });
        let Some(raw_value) = values.as_ref().and_then(|m| m.get(key)) else {
            continue;
        };
        let eff_origin = match effective_production_origin(Some(record), raw_value) {
            Some(AI) => {
                counts.ai += 1;
                AI
            }
            Some(AI_EDITED) => {
                counts.ai_edited += 1;
                AI_EDITED
            }
            _ => continue,
        };
        rows.push(ProvenanceRow {
            id: String::new(),
            file: file.to_owned(),
            key: key.to_owned(),
            span: Span::default(),
            scene: String::new(),
            origin: eff_origin.to_owned(),
            task: record.task.clone(),
            model: record.model.clone(),
            at: record.at.clone(),
            text: raw_value.trim().to_owned(),
        });
    }
    (rows, counts)
}

/// 項目の値の文字（一覧と比べるため）。フロントマターの値は文字列ならそのまま、ほかは JSON。本文は前後の空白を
/// 除く。無い・空なら `None`。
fn field_value(text: &str, key: &str) -> Option<String> {
    if key == BODY_KEY {
        let body = body_of(text).trim();
        return (!body.is_empty()).then(|| body.to_owned());
    }
    match front_fields(text).ok()?.get(key)? {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) if s.trim().is_empty() => None,
        serde_json::Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// 一覧の項目の数（T4-3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct FieldCounts {
    pub ai: usize,
    pub ai_edited: usize,
}

/// 今ある企画書とエントリの項目のうち、今の出自が `ai` か `ai-edited` の項目（ファイルとキーの順。T4-3）。
/// 内容は作品フォルダのファイルから読む（書き換えは画面がすぐ書くので、保存していない内容は無い）。
pub fn provenance_field_rows(
    root: &Path,
    _project: &Project,
    provenance: &Provenance,
) -> (Vec<ProvenanceRow>, FieldCounts) {
    let mut rows = Vec::new();
    let mut counts = FieldCounts::default();
    let mut texts: BTreeMap<&str, Option<String>> = BTreeMap::new();
    for ((file, key), record) in provenance.latest_fields() {
        if !is_field_file(file) {
            continue;
        }
        let text = texts.entry(file).or_insert_with(|| {
            let full = root.join(file);
            if crate::project::ensure_inside_root(root, &full).is_err() {
                return None;
            }
            fs::read_to_string(&full).ok()
        });
        let Some(value) = text.as_deref().and_then(|t| field_value(t, key)) else {
            continue;
        };
        match record.origin.as_str() {
            AI => counts.ai += 1,
            AI_EDITED => counts.ai_edited += 1,
            _ => continue,
        }
        rows.push(ProvenanceRow {
            id: String::new(),
            file: file.to_owned(),
            key: key.to_owned(),
            span: Span::default(),
            scene: String::new(),
            origin: record.origin.clone(),
            task: record.task.clone(),
            model: record.model.clone(),
            at: record.at.clone(),
            text: value,
        });
    }
    (rows, counts)
}

/// 人が企画書かエントリを書くとき（フォーム、本文の欄、ソース表示）、今の出自が `ai` の項目のうち値が変わった
/// ものの記録（`ai-edited`。タスクとモデルは前の記録から。T4-3）。`before` は書く前のディスクの内容。
/// フロントマターの項目は、書く前と書いた後のフロントマターを両方読めたときだけ比べる（ソース表示で YAML を
/// 壊した・直したときに、値の分からない項目を「変わった」と数えない）。
pub fn edited_ai_fields(
    file: &str,
    before: &str,
    after: &str,
    provenance: &Provenance,
    at: &str,
) -> Vec<Record> {
    let comparable = front_fields(before).is_ok() && front_fields(after).is_ok();
    provenance
        .latest_fields()
        .into_iter()
        .filter(|((f, key), record)| {
            *f == file
                && record.origin == AI
                && (*key == BODY_KEY || comparable)
                && field_value(before, key) != field_value(after, key)
        })
        .map(|((_, key), record)| Record {
            file: Some(file.to_owned()),
            key: Some(key.to_owned()),
            origin: AI_EDITED.to_owned(),
            task: record.task.clone(),
            model: record.model.clone(),
            at: at.to_owned(),
            ..Record::default()
        })
        .collect()
}

/// 同じパスにファイルを作り直したとき（消したエントリと同じIDで作った、名前の変更の移り先など）、そのパスに
/// 残っている AI の項目の記録を人の記録（`human`）で打ち消す（古い記録を新しいファイルの項目に適用しない。T4-3）。
pub fn reset_field_records(provenance: &Provenance, file: &str, at: &str) -> Vec<Record> {
    provenance
        .latest_fields()
        .into_iter()
        .filter(|((f, _), record)| *f == file && record.origin != HUMAN)
        .map(|((_, key), _)| Record {
            file: Some(file.to_owned()),
            key: Some(key.to_owned()),
            origin: HUMAN.to_owned(),
            at: at.to_owned(),
            ..Record::default()
        })
        .collect()
}

/// ファイルの名前が変わったとき（エントリのIDを変えた）、そのファイルの項目の今の記録を、新しいパスでコピーしたもの
/// （出自と時刻はそのまま。T4-3）。
pub fn moved_field_records(provenance: &Provenance, from: &str, to: &str) -> Vec<Record> {
    provenance
        .latest_fields()
        .into_iter()
        .filter(|((f, _), _)| *f == from)
        .map(|((_, key), record)| Record {
            file: Some(to.to_owned()),
            key: Some(key.to_owned()),
            ..record.clone()
        })
        .collect()
}

/// 一覧の既定の置き場所。
pub const PROVENANCE_EXPORT_FILE: &str = "export/provenance.csv";

/// 一覧を作品フォルダの `export/provenance.csv` に書く。作品フォルダ外へのリンクは拒否する。
pub fn write_provenance_csv(root: &Path, rows: &[ProvenanceRow]) -> Result<PathBuf, ProjectError> {
    let path = root.join(PROVENANCE_EXPORT_FILE);
    if let Some(dir) = path.parent() {
        crate::project::ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    crate::project::ensure_inside_root(root, &path)?;
    write_source(root, PROVENANCE_EXPORT_FILE, &provenance_csv(rows))?;
    Ok(path)
}

/// 保存の前後で文字が変わった行のうち、今の出自が `ai` の行IDの記録（`ai-edited`。タスクとモデルは前の記録から）。
///
/// - `before` は人が直し始めた元の本文（読んだか、保存したか）、`external` は今のディスクの内容（外部で変わって
///   いて、自分の変更を残したときは外部の内容）、`after` は保存する本文。元とも外部の内容とも違う行だけを、人が
///   直した行に数える（外部で変わった行を、人が直したと数えない）。字下げと行IDの前後の空白の違いは数えない。
/// - 行をつないだとき：元にあった AI の行（`ai`・`ai-edited`）が無くなり、元でそのすぐ前にあった行が残って
///   文字が変わり、無くなった行の文字（字下げを除く）を含めば、つないだとみなし、残った行が人の行でも
///   `ai-edited` にする（AI の文を含むため）。
pub fn edited_ai_lines(
    before: &str,
    external: Option<&str>,
    after: &str,
    options: &ParseOptions,
    provenance: &Provenance,
    at: &str,
) -> Vec<Record> {
    let order: Vec<String> = id_lines(before, options)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let before = line_texts(before, options);
    let external = external.map(|t| line_texts(t, options)).unwrap_or_default();
    let after = line_texts(after, options);
    let latest = provenance.latest();
    let edited = |id: &str| -> bool {
        match (before.get(id), after.get(id)) {
            (Some(old), Some(new)) => old != new && external.get(id) != Some(new),
            _ => false,
        }
    };
    let is_ai = |id: &str| {
        latest
            .get(id)
            .is_some_and(|r| r.origin == AI || r.origin == AI_EDITED)
    };
    let mut out: Vec<Record> = Vec::new();
    let mut push = |id: &str, from: Option<&Record>| {
        if out.iter().any(|r| r.line == id) {
            return;
        }
        let (task, model) = from.map_or((String::new(), String::new()), |r| {
            (r.task.clone(), r.model.clone())
        });
        out.push(Record {
            line: id.to_owned(),
            origin: AI_EDITED.to_owned(),
            task,
            model,
            at: at.to_owned(),
            ..Record::default()
        });
    };
    for id in &order {
        let record = latest.get(id.as_str()).copied();
        // 直した AI の行。
        if edited(id) && record.is_some_and(|r| r.origin == AI) {
            push(id, record);
        }
    }
    for (i, id) in order.iter().enumerate() {
        // つないだ行：無くなった AI の行の、すぐ前の行が残って文字が変わり、無くなった行の文字を含む。
        if after.contains_key(id) || !is_ai(id) {
            continue;
        }
        let Some(prev) = i.checked_sub(1).and_then(|p| order.get(p)) else {
            continue;
        };
        let removed = before.get(id).map(|t| t.trim_matches([' ', '\t', '　']));
        let absorbed = match (removed, after.get(prev)) {
            (Some(removed), Some(now)) => !removed.is_empty() && now.contains(removed),
            _ => false,
        };
        let prev_record = latest.get(prev.as_str()).copied();
        if absorbed && edited(prev) && prev_record.is_none_or(|r| r.origin != AI_EDITED) {
            push(prev, latest.get(id.as_str()).copied());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso8601_utc(1_791_417_600 + 3_723), "2026-10-08T01:02:03Z");
    }

    #[test]
    fn reads_and_skips() {
        let p = parse_provenance(
            "{\"line\":\"aaaa\",\"origin\":\"ai\",\"task\":\"t\",\"model\":\"m\",\"at\":\"x\"}\nnot json\n{\"line\":\"\",\"origin\":\"ai\"}\n\n{\"line\":\"aaaa\",\"origin\":\"ai-edited\"}\n",
        );
        assert_eq!(p.records.len(), 2);
        assert_eq!(
            p.problems.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(p.latest()["aaaa"].origin, "ai-edited");
    }

    #[test]
    fn edited_lines() {
        let options = ParseOptions::default();
        let before = "## a #s1\n灯「やあ」 ^aaaa\n　地の文。 ^aaab\n　人の行。 ^aaac\n";
        let after =
            "## a #s1\n灯「やあ、来たね」 ^aaaa\n　地の文。 ^aaab\n　人の行を直した。 ^aaac\n";
        let p = parse_provenance(
            "{\"line\":\"aaaa\",\"origin\":\"ai\",\"task\":\"t\",\"model\":\"m\",\"at\":\"x\"}\n{\"line\":\"aaab\",\"origin\":\"ai\"}\n",
        );
        let edited = edited_ai_lines(before, Some(before), after, &options, &p, "now");
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0].line, "aaaa");
        assert_eq!(edited[0].origin, "ai-edited");
        assert_eq!(
            (edited[0].task.as_str(), edited[0].at.as_str()),
            ("t", "now")
        );
    }

    /// ロックファイルは、ほかのスレッドが作って消す。取得の途中で無くなっても、失敗せずに順番を待つ。
    #[test]
    fn lock_waits_while_others_create_and_delete_it() {
        let root = std::env::temp_dir().join(format!("scn-core-prov-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let errors: Vec<String> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        (0..200)
                            .filter_map(|_| acquire_provenance_lock(&root).err())
                            .map(|e| e.to_string())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().unwrap())
                .collect()
        });
        assert_eq!(errors, Vec::<String>::new());
        fs::remove_dir_all(&root).unwrap();
    }

    /// 異常終了で残った古いロックファイルは消して取得する。消せないときは、待ち続けずに拒否する。
    #[cfg(unix)]
    #[test]
    fn stale_lock_is_removed_or_refused() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("scn-core-prov-stale-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let ai = root.join("ai");
        fs::create_dir_all(&ai).unwrap();
        let put_stale = || {
            let file = fs::File::create(root.join(PROVENANCE_LOCK_FILE)).unwrap();
            file.set_modified(SystemTime::now() - std::time::Duration::from_secs(60))
                .unwrap();
        };
        put_stale();
        drop(acquire_provenance_lock(&root).unwrap());
        assert!(!root.join(PROVENANCE_LOCK_FILE).exists());

        put_stale();
        fs::set_permissions(&ai, fs::Permissions::from_mode(0o555)).unwrap();
        let refused = acquire_provenance_lock(&root).err();
        fs::set_permissions(&ai, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(refused, Some(ProjectError::Refused(_))));
        fs::remove_dir_all(&root).unwrap();
    }
}
