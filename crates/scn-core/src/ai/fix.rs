//! 全指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成（Phase 6 Wave 1、T6-06、D103）。
//!
//! - `FindingFixSceneRequest`・`with_finding_fix_scene_request`：新組み込みタスク `finding_fix_scene` 用の厳格なシーン修正依頼。
//! - `FindingFixHint`・`apply_fix_hint`：`route` 引数と直交する型付き補足情報（`draft_concept`・`draft_entries`・`branch_ideas`・
//!   `plot_sync`・`character_overhaul`・`finding_fix_scene` 共通）。
//! - `resolve_diagnostic_fix`：実解析済みの AST・IR・索引・設定DB・`project_blocks`・`flowedit::insert_choice` に基づき、
//!   各検証診断に対して安全に採用可能な修正アクションのみを返す適合解決器。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::context::ContextSources;
use super::develop::{append_prompt, editable_fields, entry_display_name};
use super::proposal::project_blocks;
use super::refine::{fence_untrusted_block, has_disallowed_control};
use super::task::{AiTask, DiffScope, TaskOutput};
use crate::Span;
use crate::bible::missing_refs;
use crate::flowedit::insert_choice;
use crate::index::build_index;
use crate::ir::Ir;
use crate::project::Project;

const MAX_MESSAGE_CHARS: usize = 2_000;
const MAX_SOURCE_CHARS: usize = 120;
const MAX_HINT_CHARS: usize = 1_000;
const MAX_EXCERPT_CHARS: usize = 600;
const MAX_VALID_REF_IDS: usize = 40;
const MAX_SYNOPSIS_EXCERPT_CHARS: usize = 600;

/// 全角記号誤入力（W406）の確定的半角変換表（`app/src/editor/quickfix.ts` と同一規則）。
const W406_FULLWIDTH: [(&str, &str); 5] = [
    ("＠", "@"),
    ("－＞", "->"),
    ("ー＞", "->"),
    ("＞", "->"),
    ("＃＃", "##"),
];

/// 指摘・検証診断からシーン内の行差分修正案を作るリクエスト（`finding_fix_scene`、T6-06・D103）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingFixSceneRequest {
    /// 指摘・診断の発生元（例："tone_check"・"setting_check"・"plot_review"・"check:W203"）。
    pub source: String,
    /// 修正対象のシーンID（必須・実在検証）。
    pub scene: String,
    /// 対象行ID（任意・`^` 除去＋形式検証＋シーン所属検証）。
    #[serde(default)]
    pub line: Option<String>,
    /// 対象行のテキスト抜粋（任意・診断箇所の特定補助）。
    #[serde(default)]
    pub excerpt: Option<String>,
    /// 診断コード（任意：例 "W203"・"I204"・"W506"）。
    #[serde(default)]
    pub code: Option<String>,
    /// 指摘・診断メッセージ（必須）。
    pub message: String,
    /// 修正方法のヒントや補足（任意）。
    #[serde(default)]
    pub hint: Option<String>,
    /// true のとき `line` に一致する 1 行のみを `DiffScope::LineIds` で許可する。
    #[serde(default)]
    pub strict_line_scope: bool,
}

/// `route` 引数から独立した、指摘・診断修正用の型付き補足引数（T6-06、D103）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingFixHint {
    /// 発生元（例："plot_review"・"concept_questions"・"check:W806"）。
    pub source: String,
    /// 診断コード（任意）。
    #[serde(default)]
    pub code: Option<String>,
    /// 指摘・診断の内容（必須）。
    pub message: String,
    /// 補足ヒント（任意）。
    #[serde(default)]
    pub hint: Option<String>,
    /// `draft_entries` 用：作成を期待する型ID（返却候補の絞り込みに使用）。
    #[serde(default)]
    pub target_entry_type: Option<String>,
    /// `draft_entries` 用：作成を期待するエントリID（返却候補の絞り込みに使用）。
    #[serde(default)]
    pub target_entry_id: Option<String>,
    /// `draft_entries` 用：表示名候補（W202 未登録話者など）。
    #[serde(default)]
    pub target_entry_name: Option<String>,
    /// `character_overhaul` 用：参照項目（`ref<T>` / `ref<scene>`）のキー（有効 ID 一覧を自動添付）。
    #[serde(default)]
    pub ref_field_key: Option<String>,
    /// `branch_ideas` 用：接続先として誘導するシーンID（W504 到達不能シーン接続用）。
    #[serde(default)]
    pub target_scene_id: Option<String>,
    /// `draft_concept` 用：企画書へ追記するエンディングID（W702 用）。
    #[serde(default)]
    pub target_ending_id: Option<String>,
}

/// 検証画面での W504 接続元シーン候補 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneChoiceOption {
    pub id: String,
    pub title: String,
    pub file: String,
}

/// 検証診断 1 件に対する実行可能な修正アクション（T6-06、D103）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiagnosticFixAction {
    /// 本文行の AI 差分修正（`finding_fix_scene`、`strict_line_scope: true`）。
    SceneDiff {
        label: String,
        scene: String,
        line: String,
        excerpt: String,
        strict_line_scope: bool,
    },
    /// W406（全角記号誤入力）の確定的 1 クリック修正（LLM 不要）。
    QuickfixW406 {
        label: String,
        file: String,
        span: Span,
        symbol: String,
        halfwidth_preview: String,
        escape_preview: String,
    },
    /// 設定DBエントリの項目修正案（`character_overhaul`、`field_candidates`）。
    EntryOverhaul {
        label: String,
        entry_path: String,
        field_key: String,
        direction: String,
        ref_field_key: Option<String>,
    },
    /// 欠落エントリ／未登録話者の AI 下書き作成案（`draft_entries` + `create_ai_entry_only`）。
    CreateMissingEntry {
        label: String,
        entry_type: String,
        entry_id: String,
        suggested_name: String,
    },
    /// W702（本文エンディングが企画書に無い）の単一エンディング安全追記案（`draft_concept` + `append_concept_ending`）。
    AppendConceptEnding {
        label: String,
        ending_id: String,
        source_scene: Option<String>,
    },
    /// W503・W504・W505 の分岐つなぎ案（`branch_ideas`、`insert_choice` 事前適合済み）。
    BranchFix {
        label: String,
        /// 既に決まっている接続元シーン（W503 / W505）。W504 は `None` で `candidate_from_scenes` から選ぶ。
        from_scene: Option<String>,
        /// 接続先として誘導するシーン（W504）。
        target_scene: Option<String>,
        /// W504 用の到達可能かつ `insert_choice` 適合な接続元シーン候補一覧。
        candidate_from_scenes: Vec<SceneChoiceOption>,
    },
}

/// 検証診断 1 件に対する適合解決結果（T6-06、D103）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagnosticFixPlan {
    /// 同一リスト内複数 W806 等も一意に区別する構造化キー。
    pub identity: String,
    /// 実行可能な修正アクション（優先順。空なら既存の案内・ジャンプのみ）。
    pub actions: Vec<DiagnosticFixAction>,
    /// ボタンを出さない／無効化する際の分かりやすい理由（任意）。
    pub blocked_reason: Option<String>,
}

fn validate_short_field(label: &str, raw: &str, max_chars: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}が空です"));
    }
    if has_disallowed_control(trimmed, false) {
        return Err(format!("{label}に改行や制御文字は使えません"));
    }
    let len = trimmed.chars().count();
    if len > max_chars {
        return Err(format!(
            "{label}が長すぎます（{len}文字。上限 {max_chars}文字）"
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_multiline_field(label: &str, raw: &str, max_chars: usize) -> Result<String, String> {
    let norm = raw.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = norm.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}が空です"));
    }
    if has_disallowed_control(trimmed, true) {
        return Err(format!("{label}に使用できない制御文字が含まれています"));
    }
    let len = trimmed.chars().count();
    if len > max_chars {
        return Err(format!(
            "{label}が長すぎます（{len}文字。上限 {max_chars}文字）"
        ));
    }
    Ok(trimmed.to_owned())
}

fn is_valid_entry_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !matches!(id, "." | "..")
}

/// `finding_fix_scene`（`output: diff`）へ指摘・診断内容と厳格なシーン／行範囲制約を差し込む（T6-06、D103）。
pub fn with_finding_fix_scene_request(
    task: &AiTask,
    project: &Project,
    ir: &Ir,
    request: &FindingFixSceneRequest,
) -> Result<AiTask, String> {
    if task.output != TaskOutput::Diff {
        return Err(
            "指摘修正案の依頼は本文差分（output: diff）タスクでのみ使用できます".to_owned(),
        );
    }
    let source = validate_short_field("指摘の発生元", &request.source, MAX_SOURCE_CHARS)?;
    let scene = validate_short_field("修正対象のシーンID", &request.scene, 120)?;
    if !ir.scenes.iter().any(|s| s.id == scene) {
        return Err(format!("修正対象のシーン {scene} が見つかりません"));
    }
    let message =
        validate_multiline_field("指摘・診断の内容", &request.message, MAX_MESSAGE_CHARS)?;
    let code = match request
        .code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(c) => Some(validate_short_field("診断コード", c, 32)?),
        None => None,
    };
    let clean_line = match request
        .line
        .as_deref()
        .map(|s| s.trim().trim_start_matches('^').trim())
        .filter(|s| !s.is_empty())
    {
        Some(lid) => {
            if !super::assist::is_valid_line_id(lid) {
                return Err(format!("指摘された行ID「{lid}」の形式が正しくありません"));
            }
            let index = build_index(project, ir);
            let exists_in_scene = index
                .line_ids
                .iter()
                .any(|l| l.id == lid && l.location.scene == scene);
            if !exists_in_scene {
                return Err(format!(
                    "指摘された行ID ^{lid} がシーン {scene} に見つかりません"
                ));
            }
            Some(lid.to_owned())
        }
        None => None,
    };
    if request.strict_line_scope && clean_line.is_none() {
        return Err("対象行に限定する修正案には有効な行IDが必要です".to_owned());
    }

    let mut extra = vec![
        format!("指摘・診断の発生元：{source}"),
        format!("修正対象のシーン：{scene}"),
    ];
    if let Some(ref c) = code {
        extra.push(format!("診断コード：{c}"));
    }
    if let Some(ref lid) = clean_line {
        if request.strict_line_scope {
            extra.push(format!(
                "対象の行ID：^{lid}（この行ID 1 件だけを提案対象にし、他の行は変更しないでください）"
            ));
        } else {
            extra.push(format!(
                "指摘された行：^{lid}（この行および前後で整合が必要な行を優先して修正してください）"
            ));
        }
    }
    if let Some(raw_excerpt) = request
        .excerpt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let excerpt = validate_multiline_field("対象行の抜粋", raw_excerpt, MAX_EXCERPT_CHARS)?;
        extra.push(format!(
            "【該当箇所の抜粋】\n{}",
            fence_untrusted_block("EXCERPT", &excerpt)
        ));
    }
    extra.push(format!(
        "【指摘・診断の内容】\n{}",
        fence_untrusted_block("FINDING", &message)
    ));
    if let Some(raw_hint) = request
        .hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let hint = validate_multiline_field("修正の補足ヒント", raw_hint, MAX_HINT_CHARS)?;
        extra.push(format!(
            "【修正のヒント・補足】\n{}",
            fence_untrusted_block("HINT", &hint)
        ));
    }
    match code.as_deref() {
        Some("W203") => {
            extra.push(
                "制約（W203）：提案の `after` に改行を含めて行を分けることはできません。1行のまま簡潔に短くするか、文の途中に `{p}` を入れてメッセージウィンドウ内に収まるよう改ページしてください。"
                    .to_owned(),
            );
        }
        Some("W506") => {
            extra.push(
                "制約（W506）：この選択肢の行の条件（`if ...`）または文面だけを見直し、行き先や選択肢の構文を壊さないでください。存在しない変数やシーンは書かないでください。"
                    .to_owned(),
            );
        }
        Some("I204" | "I205" | "I206") => {
            extra.push(
                "制約（表記ゆれ）：設定DBに登録された一人称・正式名称の表記に合わせて、自然な台詞・地の文へ直してください。"
                    .to_owned(),
            );
        }
        _ => {}
    }

    let mut out = task.clone();
    out.target_scene = Some(scene);
    out.target_line = clean_line.clone();
    if request.strict_line_scope {
        out.diff_scope = clean_line.map(|lid| DiffScope::LineIds(vec![lid]));
    }
    out.prompt = append_prompt(out.prompt, &extra);
    Ok(out)
}

/// 既存タスク（`task_for` の後段）へ指摘・診断修正用の補足情報（`FindingFixHint`）を安全に差し込む（T6-06、D103）。
pub fn apply_fix_hint(
    task: &AiTask,
    project: &Project,
    ir: &Ir,
    sources: Option<&ContextSources>,
    hint: &FindingFixHint,
) -> Result<AiTask, String> {
    let source = validate_short_field("修正対象の発生元", &hint.source, MAX_SOURCE_CHARS)?;
    let message =
        validate_multiline_field("修正対象の指摘・診断", &hint.message, MAX_MESSAGE_CHARS)?;
    let code = match hint
        .code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(c) => Some(validate_short_field("診断コード", c, 32)?),
        None => None,
    };

    let mut extra = vec![match &code {
        Some(c) => format!(
            "【修正対象の指摘・診断（{source} / {c}）】\n{}",
            fence_untrusted_block("FINDING", &message)
        ),
        None => format!(
            "【修正対象の指摘・診断（{source}）】\n{}",
            fence_untrusted_block("FINDING", &message)
        ),
    }];
    if let Some(raw_note) = hint
        .hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let note = validate_multiline_field("修正のヒント", raw_note, MAX_HINT_CHARS)?;
        extra.push(format!(
            "【修正の補足・方針】\n{}",
            fence_untrusted_block("HINT", &note)
        ));
    }

    let mut out = task.clone();

    // `draft_entries`：欠落エントリ／未登録話者作成時は期待する `(type_id, id)` に厳格限定する。
    if task.output == TaskOutput::Entries {
        let raw_ty = hint
            .target_entry_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let raw_id = hint
            .target_entry_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (raw_ty, raw_id) {
            (Some(raw_ty), Some(raw_id)) => {
                let ty = validate_short_field("作成対象の型ID", raw_ty, 64)?;
                let id = validate_short_field("作成対象のエントリID", raw_id, 64)?;
                if ty == "scene" || !project.bible.types.iter().any(|t| t.id == ty) {
                    return Err(format!("作成対象の設定DB型 {ty} が定義されていません"));
                }
                if !is_valid_entry_id(&id) {
                    return Err(format!(
                        "作成対象のエントリID「{id}」の形式が正しくありません"
                    ));
                }
                let name_block = match hint
                    .target_entry_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(raw_name) => {
                        let clean_name = validate_short_field("作成対象の表示名", raw_name, 120)?;
                        format!(
                            "\n表示名候補：\n{}",
                            fence_untrusted_block("TARGET_NAME", &clean_name)
                        )
                    }
                    None => String::new(),
                };
                extra.push(format!(
                    "作成対象は 1 件のみです（type: {ty}、id: {id}）。この 1 件だけを entries 配列に含め、ほかのエントリは作らないでください。{name_block}"
                ));
                out.filter_entry_target = Some((ty, id));
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err("作成対象の型IDとエントリIDは両方そろえて指定してください".to_owned());
            }
            (None, None) => {}
        }
    }

    // `character_overhaul`（`FieldCandidates`）：参照項目（`ref<T>` / `ref<scene>`）修正時は実在する有効参照先 ID 一覧を添付する。
    if task.output == TaskOutput::FieldCandidates
        && let Some(ref_key) = hint
            .ref_field_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        && let Some(target_entry) = out.target_entry.as_ref()
        && let Some(entry) = project
            .bible
            .entries
            .iter()
            .find(|e| e.path == target_entry.path)
        && let Some(ty) = project.bible.types.iter().find(|t| t.id == entry.type_id)
        && let Some(field_def) = ty.fields.iter().find(|f| f.key == ref_key)
        && let Some(ref_target) = field_def.kind.ref_target()
    {
        let after_scene = if ref_key == "payoff" {
            entry
                .fields
                .get("setup")
                .and_then(serde_json::Value::as_str)
        } else {
            None
        };
        let (valid_ids, total_count) = valid_ref_candidates(project, ir, ref_target, after_scene);
        if valid_ids.is_empty() {
            extra.push(format!(
                "参照項目 `{ref_key}` の参照先（{ref_target}）には現在登録済みの候補がありません。"
            ));
        } else {
            let trunc_note = if total_count > valid_ids.len() {
                format!(
                    "（全 {total_count} 件中、優先 {shown} 件を抜粋。ほかの実在 ID を指定しても構いません）",
                    shown = valid_ids.len()
                )
            } else {
                "（必ず上記に実在する ID だけを選んでください）".to_owned()
            };
            extra.push(format!(
                "【項目 `{ref_key}` に指定できる実在の参照先 ID 候補（{ref_target}）】{trunc_note}\n{}",
                fence_untrusted_block("VALID_REF_IDS", &valid_ids.join("\n"))
            ));
        }
    }

    // `branch_ideas`（`Proposals`）：W504 到達不能シーン接続時は誘導先シーンを明示・強制する。
    if task.output == TaskOutput::Proposals
        && let Some(target_sc) = hint
            .target_scene_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let target_sc = validate_short_field("接続先シーンID", target_sc, 120)?;
        if !ir.scenes.iter().any(|s| s.id == target_sc) {
            return Err(format!("接続先シーン {target_sc} が見つかりません"));
        }
        extra.push(format!(
            "接続先のシーンIDは必ず `{target_sc}`（`-> {target_sc}`）にし、新しいスタブは増やさず既存の `{target_sc}` へ自然につなぐ選択肢を提案してください。"
        ));
        out.target_branch_scene = Some(target_sc);
    }

    // `draft_concept`（`Concept`）：W702 エンディング追記時は対象 ID を厳格検証して明示する。
    if task.output == TaskOutput::Concept
        && let Some(ending_id) = hint
            .target_ending_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let ending_id = validate_short_field("エンディングID", ending_id, 64)?;
        if !crate::ai::is_scene_id(&ending_id) {
            return Err(format!(
                "エンディングID「{ending_id}」の形式が正しくありません"
            ));
        }
        extra.push(format!(
            "企画書の `endings` に追記するエンディング案として、必ず `id: \"{ending_id}\"`（`name` と `intent` 付き）を返してください。既存のエンディングはシステム側で保持されます。"
        ));
    }

    // `finding_fix_scene` が `plot_review` / `thin_branches` 起点のときは対象ルート（共通ルート含む）のあらすじ抜粋を添える。
    if task.output == TaskOutput::Diff
        && matches!(source.as_str(), "plot_review" | "thin_branches")
        && let Some(sc_id) = out.target_scene.as_deref()
        && let Some(src) = sources
        && let Some(scene) = ir.scenes.iter().find(|s| s.id == sc_id)
        && let Some(syn) = src.synopses.for_route(scene.meta.route.as_deref())
    {
        let body = syn.body.trim();
        if !body.is_empty() {
            let excerpt: String = body.chars().take(MAX_SYNOPSIS_EXCERPT_CHARS).collect();
            let route_label = scene.meta.route.as_deref().unwrap_or("共通ルート");
            extra.push(format!(
                "【対象ルート「{route_label}」のあらすじ抜粋】\n{}",
                fence_untrusted_block("ROUTE_SYNOPSIS", &excerpt)
            ));
        }
    }

    out.prompt = append_prompt(out.prompt, &extra);
    Ok(out)
}

fn sanitize_label(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .chars()
        .take(80)
        .collect()
}

fn valid_ref_candidates(
    project: &Project,
    ir: &Ir,
    target: &str,
    after_scene: Option<&str>,
) -> (Vec<String>, usize) {
    if target == "scene" {
        let total = ir.scenes.len();
        let start_idx = after_scene
            .and_then(|setup| ir.scenes.iter().position(|s| s.id == setup))
            .map_or(0, |pos| pos + 1);
        let ordered = ir
            .scenes
            .iter()
            .skip(start_idx)
            .chain(ir.scenes.iter().take(start_idx));
        let list = ordered
            .take(MAX_VALID_REF_IDS)
            .map(|s| format!("- {}（{}）", s.id, sanitize_label(&s.title)))
            .collect();
        (list, total)
    } else {
        let matching: Vec<_> = project
            .bible
            .entries
            .iter()
            .filter(|e| e.type_id == target)
            .collect();
        let total = matching.len();
        let list = matching
            .into_iter()
            .take(MAX_VALID_REF_IDS)
            .map(|e| format!("- {}（{}）", e.id, sanitize_label(&entry_display_name(e))))
            .collect();
        (list, total)
    }
}

/// 検証診断 1 件に対して、実解析結果に基づく安全・確実な修正アクションを解決する（T6-06、D103）。
pub fn resolve_diagnostic_fix(
    project: &Project,
    ir: &Ir,
    code: &str,
    file: &str,
    span: Span,
    message: &str,
) -> DiagnosticFixPlan {
    let base_identity = format!("{code}\0{file}\0{}\0{}", span.start, span.end);
    match code {
        "W203" | "I204" | "I205" | "I206" | "W506" => {
            resolve_scene_line_diff(project, ir, code, file, span, base_identity)
        }
        "W202" => resolve_w202(project, ir, file, span, message, base_identity),
        "W406" => resolve_w406(project, file, span, base_identity),
        "W805" => resolve_w805(project, file, span, base_identity),
        "W806" => resolve_w806(project, ir, file, span, message),
        "W703" => resolve_w703(project, file, base_identity),
        "W702" => resolve_w702(ir, file, span, message, base_identity),
        "W503" | "W505" => resolve_w503_w505(project, ir, code, file, span, base_identity),
        "W504" => resolve_w504(project, ir, file, span, base_identity),
        _ => DiagnosticFixPlan {
            identity: base_identity,
            actions: Vec::new(),
            blocked_reason: None,
        },
    }
}

/// `file` と `span` に重なる単一の有効行 ID・シーン・抜粋を解決する。
enum LineEligibility {
    Eligible {
        scene: String,
        line_id: String,
        excerpt: String,
    },
    Blocked(String),
}

fn resolve_eligible_line(project: &Project, ir: &Ir, file: &str, span: Span) -> LineEligibility {
    let Some(source_file) = project.files.iter().find(|f| f.path == file) else {
        return LineEligibility::Blocked("対象の本文ファイルが見つかりません".to_owned());
    };
    let index = build_index(project, ir);
    // 診断の span が含まれる、または交差する行IDエントリを探す。
    let matching: Vec<_> = index
        .line_ids
        .iter()
        .filter(|l| {
            l.location.file == file
                && l.location.span.start <= span.end
                && span.start <= l.location.span.end
        })
        .collect();
    let Some(target) = matching.first().copied() else {
        return LineEligibility::Blocked(
            "該当行に有効な行ID（^xxxx）が無いため、本文差分案を作れません（未保存行なら保存して行IDを付けてから試してください）"
                .to_owned(),
        );
    };
    let blocks = project_blocks(project, ir, &[target.id.as_str()]);
    if let Some((_, reason)) = blocks.first() {
        return LineEligibility::Blocked(reason.clone());
    }
    let raw_excerpt = source_file
        .text
        .get(target.location.span.start..target.location.span.end)
        .unwrap_or_default()
        .trim();
    let excerpt: String = if raw_excerpt.chars().count() > MAX_EXCERPT_CHARS {
        let mut s: String = raw_excerpt.chars().take(MAX_EXCERPT_CHARS - 1).collect();
        s.push('…');
        s
    } else {
        raw_excerpt.to_owned()
    };
    LineEligibility::Eligible {
        scene: target.location.scene.clone(),
        line_id: target.id.clone(),
        excerpt,
    }
}

fn resolve_scene_line_diff(
    project: &Project,
    ir: &Ir,
    code: &str,
    file: &str,
    span: Span,
    identity: String,
) -> DiagnosticFixPlan {
    match resolve_eligible_line(project, ir, file, span) {
        LineEligibility::Eligible {
            scene,
            line_id,
            excerpt,
        } => {
            let label = match code {
                "W203" => "収まるように言い換え案を出す（AI）",
                "W506" => "選択肢の条件・文面の修正案を出す（AI）",
                _ => "表記をそろえる修正案を出す（AI）",
            };
            DiagnosticFixPlan {
                identity,
                actions: vec![DiagnosticFixAction::SceneDiff {
                    label: label.to_owned(),
                    scene,
                    line: line_id,
                    excerpt,
                    strict_line_scope: true,
                }],
                blocked_reason: None,
            }
        }
        LineEligibility::Blocked(reason) => DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some(reason),
        },
    }
}

fn unregistered_speaker_name(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("話者 ")?;
    let (name, _) = rest.split_once(" を設定DBのキャラクターに解決できません")?;
    let trimmed = name.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn suggest_character_id(project: &Project, speaker: &str) -> String {
    let ascii: String = speaker
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_owned();
    let base = if !ascii.is_empty() && ascii.chars().any(|c| c.is_ascii_alphanumeric()) {
        ascii
    } else {
        "new_character".to_owned()
    };
    let char_type = project.bible.character_type();
    let exists = |cand: &str| {
        project
            .bible
            .entries
            .iter()
            .any(|e| e.type_id == char_type && e.id == cand)
    };
    if !exists(&base) {
        return base;
    }
    for n in 2..=999 {
        let cand = format!("{base}_{n}");
        if !exists(&cand) {
            return cand;
        }
    }
    format!("{base}_new")
}

fn resolve_w202(
    project: &Project,
    ir: &Ir,
    file: &str,
    span: Span,
    message: &str,
    identity: String,
) -> DiagnosticFixPlan {
    let mut actions = Vec::new();
    let mut blocked_reason = None;
    if let Some(speaker) = unregistered_speaker_name(message) {
        let char_type = project.bible.character_type().to_owned();
        if project.bible.types.iter().any(|t| t.id == char_type) {
            let entry_id = suggest_character_id(project, speaker);
            actions.push(DiagnosticFixAction::CreateMissingEntry {
                label: format!("「{speaker}」のキャラ設定案をAIで作る"),
                entry_type: char_type,
                entry_id,
                suggested_name: speaker.to_owned(),
            });
        }
    }
    match resolve_eligible_line(project, ir, file, span) {
        LineEligibility::Eligible {
            scene,
            line_id,
            excerpt,
        } => {
            actions.push(DiagnosticFixAction::SceneDiff {
                label: "本文の話者表記を直す案を出す（AI）".to_owned(),
                scene,
                line: line_id,
                excerpt,
                strict_line_scope: true,
            });
        }
        LineEligibility::Blocked(reason) => {
            if actions.is_empty() {
                blocked_reason = Some(reason);
            }
        }
    }
    DiagnosticFixPlan {
        identity,
        actions,
        blocked_reason,
    }
}

/// W406（全角記号誤入力）の半角変換結果を計算する（`app/src/editor/quickfix.ts::halfwidthOf` と同一規則）。
pub fn w406_halfwidth_replacement(
    symbol: &str,
    next_char: Option<char>,
) -> Option<(String, usize)> {
    let half = W406_FULLWIDTH
        .iter()
        .find_map(|&(fw, hw)| (fw == symbol).then_some(hw))?;
    if half == "@" || matches!(next_char, None | Some(' ' | '\n' | '\r')) {
        return Some((half.to_owned(), 0));
    }
    if matches!(next_char, Some('　' | '\t')) {
        let consume = next_char.map_or(0, char::len_utf8);
        return Some((format!("{half} "), consume));
    }
    Some((format!("{half} "), 0))
}

fn resolve_w406(project: &Project, file: &str, span: Span, identity: String) -> DiagnosticFixPlan {
    let Some(source_file) = project.files.iter().find(|f| f.path == file) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("対象の本文ファイルが見つかりません".to_owned()),
        };
    };
    let Some(symbol) = source_file.text.get(span.start..span.end) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("対象の位置を読めません".to_owned()),
        };
    };
    let after = source_file.text.get(span.end..).unwrap_or_default();
    let next_char = after.chars().next();
    let Some((insert, consume)) = w406_halfwidth_replacement(symbol, next_char) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: None,
        };
    };
    let line_start = source_file
        .text
        .get(..span.start)
        .and_then(|h| h.rfind('\n'))
        .map_or(0, |n| n + 1);
    let line_end = source_file
        .text
        .get(span.end..)
        .and_then(|t| t.find('\n'))
        .map_or(source_file.text.len(), |n| span.end + n);
    let prefix = source_file
        .text
        .get(line_start..span.start)
        .unwrap_or_default();
    let rest_after_consume = source_file
        .text
        .get(span.end + consume..line_end)
        .unwrap_or_default()
        .trim_end_matches('\r');
    let rest_raw = source_file
        .text
        .get(span.start..line_end)
        .unwrap_or_default()
        .trim_end_matches('\r');
    let halfwidth_preview = format!("{prefix}{insert}{rest_after_consume}");
    let escape_preview = format!("{prefix}\\{rest_raw}");

    DiagnosticFixPlan {
        identity,
        actions: vec![DiagnosticFixAction::QuickfixW406 {
            label: format!("「{symbol}」を半角「{}」にする", insert.trim_end()),
            file: file.to_owned(),
            span,
            symbol: symbol.to_owned(),
            halfwidth_preview,
            escape_preview,
        }],
        blocked_reason: None,
    }
}

fn resolve_w805(project: &Project, file: &str, span: Span, identity: String) -> DiagnosticFixPlan {
    let Some(entry) = project.bible.entries.iter().find(|e| e.path == file) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("対象の設定DBエントリが見つかりません".to_owned()),
        };
    };
    let field_key = entry
        .key_spans
        .iter()
        .find(|(_, sp)| **sp == span)
        .map(|(k, _)| k.clone());
    let Some(key) = field_key else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some(
                "対象の項目を特定できないため、設定DBで直接修正してください".to_owned(),
            ),
        };
    };
    let editable = editable_fields(project, &entry.type_id);
    let Some(def) = editable.iter().find(|f| f.key == key) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some(format!(
                "項目 `{key}` は AI 項目案の自動編集対象外のため、設定DBで直接修正してください"
            )),
        };
    };
    let ref_field_key = def.kind.ref_target().map(|_| key.clone());
    DiagnosticFixPlan {
        identity: format!("W805\0{file}\0{key}"),
        actions: vec![DiagnosticFixAction::EntryOverhaul {
            label: format!("項目「{}」の修正案を出す（AI）", def.label),
            entry_path: entry.path.clone(),
            field_key: key.clone(),
            direction: format!(
                "設定DBの型定義（{}）に合う正しい値へ項目 `{key}` を修正してください",
                def.ty
            ),
            ref_field_key,
        }],
        blocked_reason: None,
    }
}

fn resolve_w806(
    project: &Project,
    ir: &Ir,
    file: &str,
    span: Span,
    message: &str,
) -> DiagnosticFixPlan {
    let fallback_id = format!("W806\0{file}\0{}\0{}\0{message}", span.start, span.end);
    let refs = missing_refs(project, ir);
    // 同一リスト項目に複数の欠落参照がある場合も、`(file, span, id)` で 1 件を一意特定する（M6）。
    let matched = refs.into_iter().find(|m| {
        let key_span = m
            .entry
            .key_spans
            .get(&m.field.key)
            .copied()
            .unwrap_or(Span::new(0, 0));
        m.entry.path == file
            && key_span == span
            && message.contains(&format!("の参照先 {} がありません", m.id))
    });
    let Some(m) = matched else {
        return DiagnosticFixPlan {
            identity: fallback_id,
            actions: Vec::new(),
            blocked_reason: Some("参照エラーの対象項目を特定できませんでした".to_owned()),
        };
    };
    let identity = format!(
        "W806\0{}\0{}\0{}\0{}",
        m.entry.path, m.field.key, m.target, m.id
    );
    let mut actions = Vec::new();
    let editable = editable_fields(project, &m.entry.type_id);
    if editable.iter().any(|f| f.key == m.field.key) {
        actions.push(DiagnosticFixAction::EntryOverhaul {
            label: format!("項目「{}」を実在の参照先へ直す（AI）", m.field.label),
            entry_path: m.entry.path.clone(),
            field_key: m.field.key.clone(),
            direction: format!(
                "参照先「{}」が存在しないため、項目 `{}` を実在する有効な参照先 ID へ修正してください",
                m.id, m.field.key
            ),
            ref_field_key: Some(m.field.key.clone()),
        });
    }
    // 欠落エントリの新規下書きは、実在する設定DB型かつ有効なエントリIDのときだけ提供する（scene や未定義型は除外）。
    if m.target != "scene"
        && project.bible.types.iter().any(|t| t.id == m.target)
        && is_valid_entry_id(&m.id)
    {
        let type_name = project
            .bible
            .types
            .iter()
            .find(|t| t.id == m.target)
            .map_or(m.target, |t| t.name.as_str());
        actions.push(DiagnosticFixAction::CreateMissingEntry {
            label: format!("欠けている {type_name}「{}」をAIで下書き", m.id),
            entry_type: m.target.to_owned(),
            entry_id: m.id.clone(),
            suggested_name: m.id.clone(),
        });
    }
    let blocked_reason = actions
        .is_empty()
        .then(|| "この参照先は AI による自動修正・作成の対象外です".to_owned());
    DiagnosticFixPlan {
        identity,
        actions,
        blocked_reason,
    }
}

fn resolve_w703(project: &Project, file: &str, identity: String) -> DiagnosticFixPlan {
    let Some(entry) = project.bible.entries.iter().find(|e| e.path == file) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("対象の伏線エントリが見つかりません".to_owned()),
        };
    };
    let editable = editable_fields(project, &entry.type_id);
    if !editable.iter().any(|f| f.key == "payoff") {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("伏線型に編集可能な payoff 項目がありません".to_owned()),
        };
    }
    DiagnosticFixPlan {
        identity: format!("W703\0{file}\0payoff"),
        actions: vec![DiagnosticFixAction::EntryOverhaul {
            label: "回収シーン（payoff）の候補を提案（AI）".to_owned(),
            entry_path: entry.path.clone(),
            field_key: "payoff".to_owned(),
            direction: "この伏線の仕込みと物語の流れに合う実在の回収シーン ID を `payoff` へ設定してください".to_owned(),
            ref_field_key: Some("payoff".to_owned()),
        }],
        blocked_reason: None,
    }
}

fn extract_w702_ending_id(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("エンディング ")?;
    let (id, _) = rest.split_once(" が、企画書（concept.md）の endings にありません")?;
    let id = id.trim();
    (!id.is_empty() && crate::ai::is_scene_id(id)).then_some(id)
}

fn resolve_w702(
    ir: &Ir,
    file: &str,
    span: Span,
    message: &str,
    identity: String,
) -> DiagnosticFixPlan {
    let Some(ending_id) = extract_w702_ending_id(message) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: None,
        };
    };
    let source_scene = scene_at_span(ir, file, span).map(|s| s.id.clone());
    DiagnosticFixPlan {
        identity: format!("W702\0{ending_id}"),
        actions: vec![DiagnosticFixAction::AppendConceptEnding {
            label: format!("企画書へエンディング「{ending_id}」を追記する案（AI）"),
            ending_id: ending_id.to_owned(),
            source_scene,
        }],
        blocked_reason: None,
    }
}

fn scene_at_span<'a>(ir: &'a Ir, file: &str, span: Span) -> Option<&'a crate::ir::IrScene> {
    ir.scenes
        .iter()
        .filter(|s| s.file == file && s.span.start <= span.start)
        .max_by_key(|s| s.span.start)
}

fn can_insert_choice_in(project: &Project, scene_id: &str) -> Result<String, String> {
    insert_choice(project, scene_id, scene_id, "テスト", &[]).map(|e| e.text)
}

fn resolve_w503_w505(
    project: &Project,
    ir: &Ir,
    code: &str,
    file: &str,
    span: Span,
    identity: String,
) -> DiagnosticFixPlan {
    let Some(scene) = scene_at_span(ir, file, span) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("対象のシーンを特定できませんでした".to_owned()),
        };
    };
    match can_insert_choice_in(project, &scene.id) {
        Ok(trial_text) => {
            if code == "W503" {
                let mut trial = project.clone();
                if let Some(f) = trial.files.iter_mut().find(|f| f.path == scene.file) {
                    f.text = trial_text;
                }
                let trial_ir = crate::analyze(&trial);
                let trial_idx = build_index(&trial, &trial_ir);
                let still_dead_end = crate::check::check(&trial, &trial_ir, &trial_idx)
                    .iter()
                    .any(|d| {
                        d.code == "W503"
                            && d.file == scene.file
                            && scene_at_span(&trial_ir, &d.file, d.span)
                                .is_some_and(|s| s.id == scene.id)
                    });
                if still_dead_end {
                    return DiagnosticFixPlan {
                        identity: format!("{code}\0{}", scene.id),
                        actions: Vec::new(),
                        blocked_reason: Some(
                            "既存の選択肢の中に行き先が無い枝が残っているため、新しい選択肢を足しても行き止まりが解消しません。本文で未接続の選択肢に行き先を足してください"
                                .to_owned(),
                        ),
                    };
                }
            }
            let label = if code == "W503" {
                "出口・分岐の案を出す（AI）"
            } else {
                "循環から抜ける分岐案を出す（AI）"
            };
            DiagnosticFixPlan {
                identity: format!("{code}\0{}", scene.id),
                actions: vec![DiagnosticFixAction::BranchFix {
                    label: label.to_owned(),
                    from_scene: Some(scene.id.clone()),
                    target_scene: None,
                    candidate_from_scenes: Vec::new(),
                }],
                blocked_reason: None,
            }
        }
        Err(reason) => DiagnosticFixPlan {
            identity: format!("{code}\0{}", scene.id),
            actions: Vec::new(),
            blocked_reason: Some(format!(
                "このシーンには選択肢をそのまま足せないため、本文でジャンプ先や出口を直接編集してください（{reason}）"
            )),
        },
    }
}

fn reachable_scene_ids(project: &Project, ir: &Ir) -> BTreeSet<String> {
    let mut next: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in &ir.edges {
        next.entry(edge.from.as_str())
            .or_default()
            .push(edge.to.as_str());
    }
    let Some(first) = ir.scenes.first() else {
        return BTreeSet::new();
    };
    let start = match project.settings.start_scene.as_deref() {
        Some(id) if ir.scenes.iter().any(|s| s.id == id) => id,
        _ => first.id.as_str(),
    };
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start.to_owned());
    queue.push_back(start);
    while let Some(cur) = queue.pop_front() {
        if let Some(targets) = next.get(cur) {
            for &t in targets {
                if visited.insert(t.to_owned()) {
                    queue.push_back(t);
                }
            }
        }
    }
    visited
}

const MAX_W504_CANDIDATES: usize = 24;

fn resolve_w504(
    project: &Project,
    ir: &Ir,
    file: &str,
    span: Span,
    identity: String,
) -> DiagnosticFixPlan {
    let Some(target_scene) = scene_at_span(ir, file, span) else {
        return DiagnosticFixPlan {
            identity,
            actions: Vec::new(),
            blocked_reason: Some("対象のシーンを特定できませんでした".to_owned()),
        };
    };
    let reachable = reachable_scene_ids(project, ir);
    // 同じ章の到達可能シーンを優先しつつ、大規模作品で全シーン再解析にならないよう上限 24 件で打ち切る。
    let same_file = ir.scenes.iter().filter(|s| s.file == target_scene.file);
    let other_files = ir.scenes.iter().filter(|s| s.file != target_scene.file);
    let mut candidates = Vec::new();
    for s in same_file.chain(other_files) {
        if s.id == target_scene.id || !reachable.contains(&s.id) {
            continue;
        }
        // 末尾が @エンディング または無条件ジャンプのみのシーンは事前に除外する（重い insert_choice 試行を削減）。
        let ends_with_ending = matches!(s.ops.last(), Some(crate::ir::Op::Ending { .. }));
        let has_direct_jump = matches!(s.ops.last(), Some(crate::ir::Op::Jump { .. }));
        if ends_with_ending || has_direct_jump {
            continue;
        }
        if can_insert_choice_in(project, &s.id).is_ok() {
            candidates.push(SceneChoiceOption {
                id: s.id.clone(),
                title: s.title.clone(),
                file: s.file.clone(),
            });
            if candidates.len() >= MAX_W504_CANDIDATES {
                break;
            }
        }
    }
    if candidates.is_empty() {
        return DiagnosticFixPlan {
            identity: format!("W504\0{}", target_scene.id),
            actions: Vec::new(),
            blocked_reason: Some(
                "選択肢を書き足せる到達可能な接続元シーンが見つからないため、フロー図や本文で直接つないでください"
                    .to_owned(),
            ),
        };
    }
    DiagnosticFixPlan {
        identity: format!("W504\0{}", target_scene.id),
        actions: vec![DiagnosticFixAction::BranchFix {
            label: format!(
                "選んだシーンから「{}」へつなぐ分岐案を出す（AI）",
                target_scene.id
            ),
            from_scene: None,
            target_scene: Some(target_scene.id.clone()),
            candidate_from_scenes: candidates,
        }],
        blocked_reason: None,
    }
}
