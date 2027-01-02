//! 3 骨格スタート（全編仮稿の 3 案並列生成と安全採用。Phase 7 Wave 2、T7-04、D106）。
//!
//! - 企画の数行メモから、結末と対立構造の異なる **3 骨格（各ルートあらすじ＋1 シーン 1 文の仮稿）** を生成する。
//! - OpenAI / Anthropic / Codex / AGY / Claude Code の全 5 系統に対応し、構造化出力・クラウド送信確認ダイジェスト・
//!   入力予算検証・1 回軽量 JSON 修復を備える。
//! - 採用時は既存の人間執筆シーン・非空あらすじを一切上書きせず、衝突しないシーンIDへ安全整形したうえで
//!   `status: ai-draft` スタブとして追記する。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::client::{
    AiError, CallOptions, ChatMessage, ChatRequest, OutputSchema, Received, Role, Usage, complete,
    ensure_answer, estimate_tokens, strip_thinking,
};
use super::connection::Connection;
use super::plot::{SkeletonScene, is_scene_id};
use super::repair::{
    is_repair_blocked_completion, is_truncated_stop_reason, json_syntax_diagnostic,
    refusal_or_filter_reason,
};
use super::schema::effective_output_schema_for_raw;
use scn_lang::bible::scalar_text;
use scn_lang::ir::Ir;
use scn_lang::project::Project;
use scn_lang::provenance::production_value_hash;

const MAX_PREMISE_CHARS: usize = 4_000;
const MAX_NOTES_CHARS: usize = 2_000;
const MAX_CHAR_FIELD_CHARS: usize = 160;

/// 3 骨格生成のリクエスト。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct StorySkeletonsRequest {
    /// 「どんな話か」の前提メモ（数行）。
    pub premise: String,
    /// 希望ルート数（未指定時は 2〜3）。
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub route_count: Option<u8>,
    /// 想定文字数の目安（任意）。
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable, type = "number | null"))]
    pub target_chars: Option<u64>,
    /// 追加の方向性・制約（任意）。
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub notes: Option<String>,
}

/// 1 シーン分の仮稿計画（1 文要約＋遷移先）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SkeletonScenePlan {
    pub id: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub next: Vec<String>,
}

/// 1 ルート分の仮稿計画。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SkeletonRoutePlan {
    pub name: String,
    pub synopsis: String,
    pub scenes: Vec<SkeletonScenePlan>,
}

/// 3 骨格のうち 1 案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct StorySkeletonOption {
    pub title: String,
    pub angle: String,
    pub conflict: String,
    pub ending_vision: String,
    pub routes: Vec<SkeletonRoutePlan>,
}

/// 3 骨格生成の事前確認情報（クラウド送信確認ダイジェスト・送信先・予算見積り）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct PreparedStorySkeletons {
    pub system: String,
    pub user: String,
    pub destination: String,
    pub execution_signature: String,
    pub model: String,
    pub cloud: bool,
    pub confirm_before_send: bool,
    pub digest: String,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub estimated_input_tokens: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub input_limit_tokens: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub output_limit_tokens: u64,
    pub problem: Option<String>,
}

/// 3 骨格生成の実行結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct StorySkeletonsResult {
    pub skeletons: Vec<StorySkeletonOption>,
    pub usage: Usage,
    pub model: String,
    pub repaired: bool,
    pub unread: Vec<String>,
}

/// 採用プレビュー（書き込むシーン列とあらすじ一覧）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SkeletonAdoptionPlan {
    pub scenes: Vec<SkeletonScene>,
    pub synopses: Vec<(String, String)>,
    pub remapped_ids: Vec<(String, String)>,
    pub skipped_existing_synopses: Vec<String>,
}

/// 3 骨格生成のベース JSON Schema。
pub fn story_skeletons_base_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "skeletons": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "angle": { "type": "string" },
                        "conflict": { "type": "string" },
                        "ending_vision": { "type": "string" },
                        "routes": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "synopsis": { "type": "string" },
                                    "scenes": {
                                        "type": "array",
                                        "items": {
                                            "type": "object",
                                            "properties": {
                                                "id": { "type": "string" },
                                                "title": { "type": "string" },
                                                "summary": { "type": "string" },
                                                "next": {
                                                    "type": "array",
                                                    "items": { "type": "string" }
                                                }
                                            },
                                            "required": ["id", "title", "summary", "next"],
                                            "additionalProperties": false
                                        }
                                    }
                                },
                                "required": ["name", "synopsis", "scenes"],
                                "additionalProperties": false
                            }
                        }
                    },
                    "required": ["title", "angle", "conflict", "ending_vision", "routes"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["skeletons"],
        "additionalProperties": false
    })
}

/// 接続先に応じた 3 骨格用の構造化出力スキーマを解決する（API/Codex/AGY/ClaudeCode 共通経路）。
pub fn story_skeletons_output_schema(conn: &Connection) -> Option<OutputSchema> {
    let raw = OutputSchema {
        name: "story_skeletons".to_owned(),
        schema: story_skeletons_base_schema(),
    };
    effective_output_schema_for_raw(conn, &raw)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}

/// 3 骨格生成のシステム・ユーザープロンプトを組み立てる。
pub fn assemble_story_skeletons_prompt(
    project: &Project,
    ir: &Ir,
    req: &StorySkeletonsRequest,
) -> (String, String) {
    assemble_story_skeletons_prompt_inner(project, ir, req, true)
}

fn assemble_story_skeletons_prompt_inner(
    project: &Project,
    ir: &Ir,
    req: &StorySkeletonsRequest,
    include_schema_contract: bool,
) -> (String, String) {
    let mut system = concat!(
        "あなたは分岐する物語（ADV・ビジュアルノベル）の構成設計者です。\n",
        "与えられた前提から、結末と中心となる対立構造が互いに大きく異なる **3 つの全編仮稿（skeletons）** を設計してください。\n",
        "- 必ずちょうど 3 案を `skeletons` 配列に並べてください。\n",
        "- 1 つ目の案に引きずられず、3 案それぞれの切り口（angle）・対立（conflict）・結末像（ending_vision）を明確に変えてください。\n",
        "- 各ルート（例：「共通」と個別ルート）には 2〜4 文のあらすじ（synopsis）と、1 シーン 1 文の要約（summary）を持つシーン列を並べてください。\n",
        "- シーンID（id）は半角英数字と `_` のみ（例：s101、s102）にし、全ルート・既存シーンIDと重複させないでください。\n",
        "- 各シーンの `next` には次に繋がるシーンID配列を必ず明示し、エンディング等の終端シーンだけ空配列 `[]` にしてください。\n",
        "- 出力は必ず JSON オブジェクト `{\"skeletons\": [...]}` のみとし、説明文は付けないでください。"
    )
    .to_owned();

    if include_schema_contract {
        system.push_str(
            "\n\n出力 JSON 形式：\n\
            {\"skeletons\":[{\"title\":\"案の題名\",\"angle\":\"切り口\",\"conflict\":\"中心対立\",\"ending_vision\":\"結末像\",\
            \"routes\":[{\"name\":\"共通\",\"synopsis\":\"2〜4文のあらすじ\",\
            \"scenes\":[{\"id\":\"s101\",\"title\":\"シーン題名\",\"summary\":\"1文の要約\",\"next\":[\"s102\"]}]}]}]}",
        );
    }

    let mut user = String::new();
    user.push_str("# 作品の前提\n");
    user.push_str(&truncate_chars(&req.premise, MAX_PREMISE_CHARS));
    user.push('\n');

    if let Some(rc) = req.route_count {
        user.push_str(&format!("\n希望ルート数（共通含む目安）：{rc}\n"));
    }
    if let Some(tc) = req.target_chars {
        user.push_str(&format!("想定文字数の目安：{tc} 字\n"));
    }
    if let Some(notes) = req.notes.as_deref()
        && !notes.trim().is_empty()
    {
        user.push_str("\n# 追加の方向性・制約\n");
        user.push_str(&truncate_chars(notes, MAX_NOTES_CHARS));
        user.push('\n');
    }

    if let Some(concept) = &project.concept
        && let Some(endings) = concept.endings.as_deref()
        && !endings.is_empty()
    {
        user.push_str("\n# 企画書に登録済みのエンディング案\n");
        for e in endings.iter().take(20) {
            user.push_str(&format!("- {}\n", e.id));
        }
    }

    let char_type = project.bible.character_type();
    let chars: Vec<String> = project
        .bible
        .entries
        .iter()
        .filter(|e| e.type_id == char_type)
        .take(12)
        .map(|e| {
            let name = e
                .fields
                .get("name")
                .and_then(scalar_text)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| e.id.clone());
            // 組み込み character.yaml は `want`、カスタム型は `desire` もフォールバックする。
            let desire = e
                .fields
                .get("want")
                .or_else(|| e.fields.get("desire"))
                .and_then(scalar_text)
                .unwrap_or_default();
            let conflict = e
                .fields
                .get("conflict")
                .and_then(scalar_text)
                .unwrap_or_default();
            let mut line = format!("- {}（{}）", truncate_chars(&name, 60), e.id);
            if !desire.trim().is_empty() {
                line.push_str(&format!(
                    " 欲求：{}",
                    truncate_chars(&desire, MAX_CHAR_FIELD_CHARS)
                ));
            }
            if !conflict.trim().is_empty() {
                line.push_str(&format!(
                    " 葛藤：{}",
                    truncate_chars(&conflict, MAX_CHAR_FIELD_CHARS)
                ));
            }
            line
        })
        .collect();
    if !chars.is_empty() {
        user.push_str("\n# 既存の主なキャラクター\n");
        for line in chars {
            user.push_str(&line);
            user.push('\n');
        }
    }

    if !ir.scenes.is_empty() {
        let existing: Vec<&str> = ir.scenes.iter().map(|s| s.id.as_str()).take(80).collect();
        user.push_str("\n# 既存のシーンID（重複させないこと）\n");
        user.push_str(&existing.join(", "));
        user.push('\n');
    }

    (system, user)
}

/// 3 骨格生成の送信内容・予算・クラウド確認ダイジェストを事前に組み立てる。
pub fn prepare_story_skeletons(
    conn: &Connection,
    project: &Project,
    ir: &Ir,
    req: &StorySkeletonsRequest,
) -> PreparedStorySkeletons {
    let schema = story_skeletons_output_schema(conn);
    let (system, user) = assemble_story_skeletons_prompt_inner(project, ir, req, schema.is_none());
    let budget = conn.budget();
    let output_limit_tokens = budget.output();
    let input_limit_tokens = budget.context_tokens.saturating_sub(output_limit_tokens);
    let wire_schema_tokens = schema
        .as_ref()
        .and_then(|s| serde_json::to_string(&s.schema).ok())
        .map_or(0, |s| estimate_tokens(&s));
    let estimated_input_tokens = estimate_tokens(&system)
        .saturating_add(estimate_tokens(&user))
        .saturating_add(wire_schema_tokens);

    let problem = if req.premise.trim().is_empty() {
        Some("「どんな話か」の前提を入力してください".to_owned())
    } else if estimated_input_tokens > input_limit_tokens {
        Some(format!(
            "送信内容（約 {estimated_input_tokens} トークン）が接続先の入力上限（{input_limit_tokens} トークン）を超えています。前提や制約を短くするか、コンテキスト長の大きい接続先を選んでください。"
        ))
    } else {
        None
    };

    let destination = conn.destination();
    let execution_signature = conn.execution_signature();
    let digest = production_value_hash(&format!(
        "{destination}\u{0}{execution_signature}\u{0}{system}\u{0}{user}"
    ));

    PreparedStorySkeletons {
        system,
        user,
        destination,
        execution_signature,
        model: conn.model_label().to_owned(),
        cloud: conn.cloud,
        confirm_before_send: conn.confirm_before_send,
        digest,
        estimated_input_tokens,
        input_limit_tokens,
        output_limit_tokens,
        problem,
    }
}

/// 応答文字列から JSON オブジェクト／配列を切り出してパースする。
fn extract_json_value(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    let mut in_fence = false;
    let mut block = String::new();
    for line in trimmed.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            if in_fence {
                if let Ok(v) = serde_json::from_str::<Value>(block.trim()) {
                    return Some(v);
                }
                block.clear();
                in_fence = false;
            } else {
                in_fence = true;
            }
        } else if in_fence {
            block.push_str(line);
            block.push('\n');
        }
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end > start {
        let slice = trimmed.get(start..=end)?;
        if let Ok(v) = serde_json::from_str::<Value>(slice) {
            return Some(v);
        }
    }
    None
}

fn sanitize_single_line(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_scene_id(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// 3 骨格応答をパース・検証する。
pub fn parse_story_skeletons(text: &str) -> (Vec<StorySkeletonOption>, Vec<String>) {
    let (cleaned, _) = strip_thinking(text);
    let mut unread = Vec::new();
    let Some(val) = extract_json_value(&cleaned) else {
        if !cleaned.trim().is_empty() {
            unread.push(format!(
                "応答を JSON として読み取れませんでした（{}）",
                json_syntax_diagnostic(&cleaned)
            ));
        }
        return (Vec::new(), unread);
    };

    let arr = match val {
        Value::Object(mut obj) => match obj.remove("skeletons") {
            Some(Value::Array(items)) => items,
            _ => {
                unread.push("JSON に `skeletons` 配列がありませんでした".to_owned());
                return (Vec::new(), unread);
            }
        },
        Value::Array(items) => items,
        _ => {
            unread.push("応答のルートがオブジェクトまたは配列ではありませんでした".to_owned());
            return (Vec::new(), unread);
        }
    };

    let mut out = Vec::new();
    for (idx, item) in arr.into_iter().enumerate() {
        let Ok(raw) = serde_json::from_value::<StorySkeletonOption>(item) else {
            unread.push(format!("骨格案 {} の構造を読み取れませんでした", idx + 1));
            continue;
        };
        let title = sanitize_single_line(&raw.title);
        if title.is_empty() {
            unread.push(format!("骨格案 {} の題名が空でした", idx + 1));
            continue;
        }
        let mut routes = Vec::new();
        for (route_idx, route) in raw.routes.into_iter().enumerate() {
            let route_clean = sanitize_single_line(&route.name);
            let Ok(route_name) = scn_lang::flowedit::meta_value(&route_clean) else {
                if !route_clean.is_empty() {
                    unread.push(format!(
                        "骨格案「{title}」のルート名「{route_clean}」はメタ情報として不正なため飛ばしました"
                    ));
                }
                continue;
            };
            let mut scenes = Vec::new();
            for sc in route.scenes {
                let sc_title = sanitize_single_line(&sc.title);
                if sc_title.is_empty() {
                    continue;
                }
                let clean_id = normalize_scene_id(&sc.id);
                let id = if is_scene_id(&clean_id) {
                    clean_id
                } else {
                    format!("sk{}_{}_{}", idx + 1, route_idx + 1, scenes.len() + 1)
                };
                let summary_clean = sanitize_single_line(&sc.summary);
                let summary = scn_lang::ideas::summary_line(&summary_clean).unwrap_or_default();
                let mut next = Vec::new();
                for n in sc.next {
                    let norm = normalize_scene_id(&n);
                    if is_scene_id(&norm) {
                        next.push(norm);
                    } else if !n.trim().is_empty() {
                        unread.push(format!(
                            "骨格案「{title}」のシーン {id} の不正な遷移先「{}」を除外しました",
                            n.trim()
                        ));
                    }
                }
                scenes.push(SkeletonScenePlan {
                    id,
                    title: sc_title,
                    summary,
                    next,
                });
            }
            if scenes.is_empty() {
                unread.push(format!(
                    "骨格案「{title}」のルート「{route_name}」には有効なシーンがありませんでした"
                ));
                continue;
            }
            routes.push(SkeletonRoutePlan {
                name: route_name,
                synopsis: route.synopsis.trim().to_owned(),
                scenes,
            });
        }
        if routes.is_empty() {
            unread.push(format!("骨格案「{title}」に有効なルートがありませんでした"));
            continue;
        }
        out.push(StorySkeletonOption {
            title,
            angle: sanitize_single_line(&raw.angle),
            conflict: sanitize_single_line(&raw.conflict),
            ending_vision: sanitize_single_line(&raw.ending_vision),
            routes,
        });
    }

    (out, unread)
}

/// 選択された 1 骨格を安全に採用するためのシーン列・あらすじ計画を作る（既存 ID と絶対に衝突させず、メタ情報注入を拒否する）。
pub fn plan_skeleton_adoption(
    ir: &Ir,
    existing_synopsis_routes: &BTreeSet<String>,
    option: &StorySkeletonOption,
) -> Result<SkeletonAdoptionPlan, String> {
    let mut used_ids: BTreeSet<String> = ir.scenes.iter().map(|s| s.id.clone()).collect();
    let mut remapped_ids = Vec::new();

    // 事前検証（IPC 経由の不正な route / title / summary 注入をフェイルクローズで拒否する）。
    type ValidatedScene<'a> = (&'a SkeletonScenePlan, String, Option<String>);
    type ValidatedRoute<'a> = (String, String, Vec<ValidatedScene<'a>>);
    let mut clean_routes: Vec<ValidatedRoute<'_>> = Vec::with_capacity(option.routes.len());
    for (r_idx, route) in option.routes.iter().enumerate() {
        let Ok(route_name) = scn_lang::flowedit::meta_value(&route.name) else {
            return Err(format!(
                "ルート {} の名前「{}」に改行や記号形式の誤りがあるため採用できません",
                r_idx + 1,
                sanitize_single_line(&route.name)
            ));
        };
        let mut route_scenes = Vec::with_capacity(route.scenes.len());
        for (s_idx, sc) in route.scenes.iter().enumerate() {
            if sc.title.trim().is_empty()
                || sc.title.contains(['\n', '\r'])
                || sc.title.chars().any(char::is_control)
            {
                return Err(format!(
                    "ルート「{route_name}」のシーン {} の題名が空か制御文字を含んでいます",
                    s_idx + 1
                ));
            }
            let summary = if sc.summary.trim().is_empty() {
                None
            } else {
                let Some(valid) = scn_lang::ideas::summary_line(&sc.summary) else {
                    return Err(format!(
                        "シーン「{}」の要約がメタ情報として不正な形式です",
                        sc.title.trim()
                    ));
                };
                Some(valid)
            };
            route_scenes.push((sc, sc.title.trim().to_owned(), summary));
        }
        clean_routes.push((route_name, route.synopsis.trim().to_owned(), route_scenes));
    }

    // 1 パス目：各位置 `(route_idx, scene_idx)` ごとに必ず一意なシーン ID を割り当てる。
    let mut assigned_by_pos: Vec<Vec<String>> = Vec::with_capacity(clean_routes.len());
    let mut per_route_map: Vec<BTreeMap<String, String>> = Vec::with_capacity(clean_routes.len());
    let mut global_map: BTreeMap<String, String> = BTreeMap::new();

    for (r_idx, (_, _, route_scenes)) in clean_routes.iter().enumerate() {
        let mut row = Vec::with_capacity(route_scenes.len());
        let mut rmap = BTreeMap::new();
        for (s_idx, (sc, _, _)) in route_scenes.iter().enumerate() {
            let norm = normalize_scene_id(&sc.id);
            let base = if is_scene_id(&norm) {
                norm
            } else {
                format!("sk_{}_{}", r_idx + 1, s_idx + 1)
            };
            let assigned = if used_ids.insert(base.clone()) {
                base.clone()
            } else {
                let mut n = 2usize;
                loop {
                    let cand = format!("{base}_{n}");
                    if used_ids.insert(cand.clone()) {
                        break cand;
                    }
                    n = n.saturating_add(1);
                }
            };
            if assigned != sc.id {
                remapped_ids.push((sc.id.clone(), assigned.clone()));
            }
            rmap.entry(sc.id.clone())
                .or_insert_with(|| assigned.clone());
            let norm_key = normalize_scene_id(&sc.id);
            if !norm_key.is_empty() {
                rmap.entry(norm_key.clone())
                    .or_insert_with(|| assigned.clone());
                global_map
                    .entry(norm_key)
                    .or_insert_with(|| assigned.clone());
            }
            global_map
                .entry(sc.id.clone())
                .or_insert_with(|| assigned.clone());
            row.push(assigned);
        }
        assigned_by_pos.push(row);
        per_route_map.push(rmap);
    }

    // 2 パス目：一意 ID を使って SkeletonScene 列と synopses を構築。
    // 明示 `next: []` は終端シーンとして尊重し、兄弟分岐へ勝手に接続しない。
    let mut scenes = Vec::new();
    let mut synopses = Vec::new();
    let mut skipped_existing_synopses = Vec::new();
    let mut seen_routes = BTreeSet::new();

    for (r_idx, (route_name, synopsis, route_scenes)) in clean_routes.into_iter().enumerate() {
        if seen_routes.insert(route_name.clone()) && !synopsis.is_empty() {
            if existing_synopsis_routes.contains(&route_name) {
                skipped_existing_synopses.push(route_name.clone());
            } else {
                synopses.push((route_name.clone(), synopsis));
            }
        }
        let Some(row_ids) = assigned_by_pos.get(r_idx) else {
            continue;
        };
        let rmap = per_route_map.get(r_idx);
        for (s_idx, (sc, sc_title, sc_summary)) in route_scenes.into_iter().enumerate() {
            let Some(mapped_id) = row_ids.get(s_idx).cloned() else {
                continue;
            };
            let mut body = Vec::new();
            let mut targets = Vec::new();
            for raw_next in &sc.next {
                let norm = normalize_scene_id(raw_next);
                let resolved = rmap
                    .and_then(|m| m.get(raw_next).or_else(|| m.get(&norm)))
                    .or_else(|| global_map.get(raw_next).or_else(|| global_map.get(&norm)))
                    .cloned()
                    .or_else(|| {
                        ir.scenes
                            .iter()
                            .find(|s| s.id == *raw_next || s.id == norm)
                            .map(|s| s.id.clone())
                    });
                if let Some(to) = resolved
                    && to != mapped_id
                    && !targets.contains(&to)
                {
                    targets.push(to);
                }
            }

            if targets.len() == 1 {
                if let Some(to) = targets.first() {
                    body.push(format!("-> {to}"));
                }
            } else if targets.len() > 1 {
                body.push("@選択 分岐を選ぶ".to_owned());
                for (ti, to) in targets.iter().enumerate() {
                    body.push(format!("- 選択肢 {}", ti + 1));
                    body.push(format!("  -> {to}"));
                }
                body.push("@end".to_owned());
            }

            scenes.push(SkeletonScene {
                id: mapped_id,
                title: sc_title,
                summary: sc_summary,
                route: Some(route_name.clone()),
                lines: body,
            });
        }
    }

    Ok(SkeletonAdoptionPlan {
        scenes,
        synopses,
        remapped_ids,
        skipped_existing_synopses,
    })
}

/// 3 骨格を AI で生成する（クラウド送信確認・予算検証・構造化出力・JSON 崩れ時の 1 回軽量修復つき）。
#[allow(clippy::too_many_arguments)]
pub fn run_story_skeletons(
    conn: &Connection,
    api_key: Option<&str>,
    project: &Project,
    ir: &Ir,
    req: &StorySkeletonsRequest,
    confirmed_digest: Option<&str>,
    timeout: Duration,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(Received<'_>),
) -> Result<StorySkeletonsResult, AiError> {
    let prepared = prepare_story_skeletons(conn, project, ir, req);
    if let Some(problem) = prepared.problem {
        return Err(AiError::Protocol(problem));
    }
    let must_confirm = conn.cloud && (conn.confirm_before_send || confirmed_digest.is_some());
    if must_confirm && confirmed_digest != Some(prepared.digest.as_str()) {
        return Err(AiError::Protocol(
            "クラウドへ送信する前の確認が必要です。送信内容を確認してから実行してください。"
                .to_owned(),
        ));
    }

    let max_tokens = u32::try_from(prepared.output_limit_tokens).ok();
    let schema = story_skeletons_output_schema(conn);
    let call_options = CallOptions {
        connect_timeout: Duration::from_secs(10),
        idle_timeout: timeout,
    };
    let chat_req = ChatRequest {
        system: Some(prepared.system),
        messages: vec![ChatMessage {
            role: Role::User,
            content: prepared.user,
        }],
        max_tokens,
        // Anthropic 思考モード・OpenAI 推論モデルで非回復 HTTP 400 になるのを防ぐため temperature は未指定とする。
        temperature: None,
        schema: schema.clone(),
        cache_breakpoint: None,
        prompt_cache_key: None,
    };

    let completion = complete(
        conn,
        api_key,
        &chat_req,
        &call_options,
        cancel,
        &mut on_progress,
    )?;
    ensure_answer(&completion, max_tokens)?;

    let mut total_usage = completion.usage;
    let (mut skeletons, mut unread) = parse_story_skeletons(&completion.text);
    let mut repaired = false;

    if let Some(reason) = refusal_or_filter_reason(&completion) {
        unread.push(reason);
    } else if is_truncated_stop_reason(completion.stop_reason.as_deref()) {
        unread.push(
            "出力トークン上限に達して応答が途中で切れました。接続先の最大出力トークンを増やすか、ルート数を絞って再実行してください。"
                .to_owned(),
        );
    } else if skeletons.is_empty() && !is_repair_blocked_completion(&completion) {
        let base_schema_json =
            serde_json::to_string(&story_skeletons_base_schema()).unwrap_or_default();
        let repair_system = "元の応答の事実・内容を変えず、指定 JSON Schema に適合する有効な JSON オブジェクト `{\"skeletons\": [...]}` だけへ整形してください。前置きやコードブロックは書かないでください。".to_owned();
        let repair_user = format!(
            "期待スキーマ：\n{base_schema_json}\n\n<broken_output>\n{}\n</broken_output>",
            completion.text.trim()
        );
        let wire_schema_tokens = schema
            .as_ref()
            .and_then(|s| serde_json::to_string(&s.schema).ok())
            .map_or(0, |s| estimate_tokens(&s));
        let repair_needed = estimate_tokens(&repair_system)
            .saturating_add(estimate_tokens(&repair_user))
            .saturating_add(wire_schema_tokens);
        if repair_needed <= prepared.input_limit_tokens {
            let repair_req = ChatRequest {
                system: Some(repair_system),
                messages: vec![ChatMessage {
                    role: Role::User,
                    content: repair_user,
                }],
                max_tokens,
                temperature: None,
                schema,
                cache_breakpoint: None,
                prompt_cache_key: None,
            };
            let mut ignore = |_: Received<'_>| {};
            match complete(
                conn,
                api_key,
                &repair_req,
                &call_options,
                cancel,
                &mut ignore,
            ) {
                Ok(fixed) => {
                    total_usage.accumulate(fixed.usage);
                    if !is_repair_blocked_completion(&fixed)
                        && ensure_answer(&fixed, max_tokens).is_ok()
                    {
                        let (fixed_skeletons, fixed_unread) = parse_story_skeletons(&fixed.text);
                        if !fixed_skeletons.is_empty() {
                            skeletons = fixed_skeletons;
                            unread = fixed_unread;
                            repaired = true;
                        }
                    }
                }
                Err(
                    err @ (AiError::Cancelled
                    | AiError::Auth { .. }
                    | AiError::CloudNotAllowed(_)
                    | AiError::NoKey(_)
                    | AiError::Insecure),
                ) => return Err(err),
                Err(_) => {}
            }
        }
    }

    Ok(StorySkeletonsResult {
        skeletons,
        usage: total_usage,
        model: conn.model_label().to_owned(),
        repaired,
        unread,
    })
}
