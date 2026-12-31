//! 俯瞰ダッシュボード（T5-13、D100）：章×キャラの出番・台詞数マトリクス、伏線の仕込み→回収タイムライン、
//! ルート／エンディング別の好感度・主要変数推移を、テキストと IR・設定DB・実行器から都度導出する。
//!
//! 独自 DB は持たず、`Project`・`Ir`・`ChapterTitle` から純粋に計算する。変数推移と伏線の未仕込み
//! 回収判定は、`route`・`playthrough` と同じ実行器（`Searcher`）を状態・イベント・バイト上限つきで走らせて算出する。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use serde::Serialize;

use crate::bible::{FORESHADOW_TYPE, plain_text, scalar_text};
use crate::concept::concept_data;
use crate::diag::Span;
use crate::ir::{ChapterTitle, Ir, IrScene, Op};
use crate::playthrough::REPLAY_MARK;
use crate::project::Project;
use crate::route::{
    EndReason, Frame, Key, MAX_CALL_DEPTH, Machine, Observer, Outcome, Searcher, Value, Variables,
    condition, initial_variables, relevant_variables,
};

/// 俯瞰ダッシュボードの経路探索で調べる状態数の上限（計画・`route` と統一）。
const MAX_STATES: usize = 20_000;
/// 周回（永続変数の値の組）の上限（`playthrough` と統一）。
const MAX_STARTS: usize = 16;
/// 探索全体で保持するイベント数の上限（ループ多用作品でのメモリ枯渇防止）。
const MAX_TOTAL_EVENTS: usize = 250_000;
/// 探索全体で保持するイベント文字列バイト数の上限（16 MiB）。
const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;
/// 1 経路あたりに保持するシーン訪問数・変数変化数の上限（異常ループのメモリ保護）。
const MAX_TRACK_ITEMS: usize = 2_000;

/// 俯瞰ダッシュボード全体のデータ。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectOverview {
    /// 章の一覧（`story/` の並び順）。
    pub chapters: Vec<OverviewChapter>,
    /// 作品に現れるルート名（登場順）。
    pub routes: Vec<String>,
    /// 全シーンの通し順（タイムライン横軸・参照解決用）。
    pub scenes: Vec<OverviewScene>,
    /// 1. 章×キャラの出番・台詞数マトリクス。
    pub appearances: AppearanceMatrix,
    /// 2. 伏線の仕込み→回収タイムライン。
    pub foreshadows: ForeshadowTimeline,
    /// 3. ルート／エンディング別の好感度・主要変数推移。
    pub variables: VariableOverview,
}

/// 章の要約。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OverviewChapter {
    pub file: String,
    pub title: Option<String>,
    pub scene_count: usize,
    pub dialogue_lines: usize,
}

/// 全シーンの通し順エントリ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OverviewScene {
    pub order: usize,
    pub id: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    pub is_stub: bool,
}

// ---- 1. 章×キャラの出番・台詞数マトリクス ----

/// 章×キャラの出番マトリクス。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppearanceMatrix {
    /// キャラクター行（登録済みキャラのあとに、未登録の登場人物があれば初出順）。
    pub characters: Vec<AppearanceCharacter>,
    /// 全体の台詞総数。
    pub total_lines: usize,
    /// 1 マスあたりの最大台詞数（ヒート濃淡の基準）。
    pub max_cell_lines: usize,
}

/// マトリクスの 1 キャラ行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppearanceCharacter {
    pub id: String,
    pub name: String,
    pub registered: bool,
    pub entry_path: Option<String>,
    pub total_lines: usize,
    pub total_shows: usize,
    pub scene_count: usize,
    pub first_scene: Option<String>,
    /// 出番がある章のセル（章の順）。
    pub cells: Vec<AppearanceCell>,
}

/// 1 キャラ × 1 章の集計セル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppearanceCell {
    pub chapter: String,
    pub lines: usize,
    pub shows: usize,
    /// その章で登場したシーン（登場順。ルート絞り込みの正確な再集計にも使う）。
    pub scenes: Vec<AppearanceSceneHit>,
}

/// 1 シーン内の出番。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppearanceSceneHit {
    pub scene_id: String,
    pub title: String,
    pub route: Option<String>,
    pub lines: usize,
    pub shows: usize,
}

// ---- 2. 伏線の仕込み→回収タイムライン ----

/// 伏線の状態区分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ForeshadowStatus {
    /// 仕込み・回収とも実在し、順序も正常。
    Resolved,
    /// 仕込みはあるが回収が未設定。
    Unpaid,
    /// 回収はあるが仕込みが未設定。
    NoSetup,
    /// 最初の仕込みより前に回収が置かれている。
    OutOfOrder,
    /// 存在しないシーン ID を指している。
    BrokenRef,
    /// 仕込みも回収も未設定。
    Empty,
}

/// タイムライン上の 1 ピン（仕込みまたは回収）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForeshadowPin {
    pub scene_id: String,
    pub exists: bool,
    pub order: Option<usize>,
    pub title: Option<String>,
    pub file: Option<String>,
    pub route: Option<String>,
}

/// 伏線に関わる人物。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForeshadowRelated {
    pub id: String,
    pub name: String,
    pub entry_path: Option<String>,
}

/// 伏線 1 件分のタイムライン行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForeshadowItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub hint: String,
    pub truth: String,
    pub related: Vec<ForeshadowRelated>,
    pub setups: Vec<ForeshadowPin>,
    pub payoffs: Vec<ForeshadowPin>,
    pub status: ForeshadowStatus,
    /// 最初の有効な仕込みから最後の有効な回収までのシーン数距離。
    pub span_scenes: Option<usize>,
    /// 仕込みを通らずに回収へ到達できる経路が見つかった（W704 相当）。
    pub bypassable: bool,
    /// 未仕込み回収の選択肢例。
    pub bypass_example: Option<Vec<String>>,
}

/// 伏線タイムライン全体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForeshadowTimeline {
    pub items: Vec<ForeshadowItem>,
    pub total_scenes: usize,
    /// 経路探索を上限に当たらず最後まで調べ切ったか（`false` のとき `bypassable == false` は未確定）。
    pub complete: bool,
    pub limit: Option<String>,
}

// ---- 3. ルート／エンディング別の好感度・主要変数推移 ----

/// 宣言済み（または本文で使われた）変数のメタ情報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OverviewVariable {
    pub key: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub declared: bool,
    pub scope: Option<String>,
    pub initial: Option<Value>,
    pub range: Option<(i64, i64)>,
    pub desc: Option<String>,
}

/// 経路種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Ending,
    Route,
}

/// 経路上で通過したシーン。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrackScene {
    pub step: usize,
    pub scene_id: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
}

/// 経路上の `@設定` による 1 回の変数変化。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrackVarChange {
    pub scene_step: usize,
    pub scene_id: String,
    pub file: String,
    pub span: Span,
    pub var: String,
    pub before: Option<Value>,
    pub after: Value,
}

/// 周回（`〔周回〕`）境界で非永続変数が初期値へ戻った記録（チャート描画用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplayReset {
    /// 周回開始シーンの `scenes` 内ステップ位置。
    pub scene_step: usize,
    /// リセット直後の全変数値（永続変数は引き継ぎ、通常変数は初期値）。
    pub values: BTreeMap<String, Value>,
}

/// 1 つのエンディングまたはルートへの代表経路における変数推移。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VariableTrack {
    pub id: String,
    pub kind: TrackKind,
    pub label: String,
    pub reached: bool,
    pub choices: Vec<String>,
    pub scenes: Vec<TrackScene>,
    pub changes: Vec<TrackVarChange>,
    pub replay_resets: Vec<ReplayReset>,
    pub final_values: BTreeMap<String, Value>,
    pub truncated: bool,
}

/// 変数推移セクション全体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VariableOverview {
    pub complete: bool,
    pub limit: Option<String>,
    pub variables: Vec<OverviewVariable>,
    pub tracks: Vec<VariableTrack>,
}

// ---- 導出ロジック ----

/// プロジェクトの俯瞰ダッシュボードデータを組み立てる。
/// `root` を渡すと `concept.md` のエンディング表示名も反映する。
pub fn build_overview(
    project: &Project,
    ir: &Ir,
    chapters: &[ChapterTitle],
    root: Option<&Path>,
) -> ProjectOverview {
    let chapter_titles: BTreeMap<&str, Option<&str>> = chapters
        .iter()
        .map(|c| (c.file.as_str(), c.title.as_deref()))
        .collect();

    // シーン通し順とルート一覧（重複シーン ID は `Searcher::enter` と同じく先勝ち）。
    let mut routes: Vec<String> = Vec::new();
    let mut seen_routes: BTreeSet<String> = BTreeSet::new();
    let mut scenes: Vec<OverviewScene> = Vec::with_capacity(ir.scenes.len());
    let mut scene_order: BTreeMap<&str, usize> = BTreeMap::new();
    let mut scene_by_id: BTreeMap<&str, &IrScene> = BTreeMap::new();
    let mut chapter_scene_counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut chapter_dialogue_counts: BTreeMap<&str, usize> = BTreeMap::new();

    for (order, scene) in ir.scenes.iter().enumerate() {
        scene_order.entry(scene.id.as_str()).or_insert(order);
        scene_by_id.entry(scene.id.as_str()).or_insert(scene);
        *chapter_scene_counts.entry(scene.file.as_str()).or_insert(0) += 1;
        if let Some(route) = &scene.meta.route
            && !route.is_empty()
            && seen_routes.insert(route.clone())
        {
            routes.push(route.clone());
        }
        scenes.push(OverviewScene {
            order,
            id: scene.id.clone(),
            title: scene.title.clone(),
            file: scene.file.clone(),
            route: scene.meta.route.clone(),
            is_stub: scene.is_stub,
        });
    }

    // 章一覧（project.files 順 ＋ IR にのみあるファイルがあれば末尾に補完）。
    let mut chapter_order: Vec<String> = Vec::new();
    let mut seen_chapters: BTreeSet<String> = BTreeSet::new();
    for file in &project.files {
        if seen_chapters.insert(file.path.clone()) {
            chapter_order.push(file.path.clone());
        }
    }
    for scene in &ir.scenes {
        if seen_chapters.insert(scene.file.clone()) {
            chapter_order.push(scene.file.clone());
        }
    }

    // 1. 出番マトリクス集計。
    let appearances = build_appearances(project, ir, &chapter_order, &mut chapter_dialogue_counts);

    let overview_chapters: Vec<OverviewChapter> = chapter_order
        .iter()
        .map(|file| OverviewChapter {
            file: file.clone(),
            title: chapter_titles
                .get(file.as_str())
                .and_then(|t| t.map(str::to_owned)),
            scene_count: chapter_scene_counts
                .get(file.as_str())
                .copied()
                .unwrap_or(0),
            dialogue_lines: chapter_dialogue_counts
                .get(file.as_str())
                .copied()
                .unwrap_or(0),
        })
        .collect();

    // 経路探索を 1 回だけ走らせ、伏線バイパス判定とルート／エンディング別変数推移の双方に使う。
    let exploration = explore_paths(project, ir, &scene_order, &scene_by_id);

    // 2. 伏線タイムライン。
    let foreshadows = build_foreshadows(
        project,
        ir.scenes.len(),
        &scene_order,
        &scene_by_id,
        &exploration,
    );

    // 3. ルート／エンディング別変数推移。
    let ending_names = ending_label_map(project, ir, root);
    let variables = build_variables(
        project,
        ir,
        &routes,
        &scene_by_id,
        &ending_names,
        &exploration,
    );

    ProjectOverview {
        chapters: overview_chapters,
        routes,
        scenes,
        appearances,
        foreshadows,
        variables,
    }
}

fn ending_label_map(project: &Project, ir: &Ir, root: Option<&Path>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Some(root) = root else {
        return map;
    };
    let concept = concept_data(root, project, ir);
    for ending in concept.endings {
        if !ending.name.is_empty() {
            map.insert(ending.id, ending.name);
        }
    }
    map
}

// ---- 1. 出番マトリクス実装 ----

struct RawSceneHit {
    scene_id: String,
    title: String,
    route: Option<String>,
    lines: usize,
    shows: usize,
}

struct CharAccum {
    id: String,
    name: String,
    registered: bool,
    entry_path: Option<String>,
    total_lines: usize,
    total_shows: usize,
    scenes_seen: usize,
    first_scene: Option<String>,
    /// chapter_file -> シーン登場記録（シーン出現順）
    by_chapter: BTreeMap<String, Vec<RawSceneHit>>,
}

fn count_scene_ops(
    ops: &[Op],
    say_counts: &mut BTreeMap<String, usize>,
    show_counts: &mut BTreeMap<String, usize>,
    seen_order: &mut Vec<String>,
    seen_set: &mut BTreeSet<String>,
    chapter_dialogues: &mut usize,
) {
    for op in ops {
        match op {
            Op::Say { speaker, .. } => {
                *chapter_dialogues += 1;
                *say_counts.entry(speaker.clone()).or_insert(0) += 1;
                if seen_set.insert(speaker.clone()) {
                    seen_order.push(speaker.clone());
                }
            }
            Op::Show { character, .. } => {
                *show_counts.entry(character.clone()).or_insert(0) += 1;
                if seen_set.insert(character.clone()) {
                    seen_order.push(character.clone());
                }
            }
            Op::Choice { options, .. } => {
                for opt in options {
                    count_scene_ops(
                        &opt.body,
                        say_counts,
                        show_counts,
                        seen_order,
                        seen_set,
                        chapter_dialogues,
                    );
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    count_scene_ops(
                        &branch.body,
                        say_counts,
                        show_counts,
                        seen_order,
                        seen_set,
                        chapter_dialogues,
                    );
                }
                if let Some(body) = else_body {
                    count_scene_ops(
                        body,
                        say_counts,
                        show_counts,
                        seen_order,
                        seen_set,
                        chapter_dialogues,
                    );
                }
            }
            _ => {}
        }
    }
}

fn build_appearances<'a>(
    project: &Project,
    ir: &'a Ir,
    chapter_order: &[String],
    chapter_dialogue_counts: &mut BTreeMap<&'a str, usize>,
) -> AppearanceMatrix {
    let char_type = project.bible.character_type();
    let mut entry_paths: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in &project.bible.entries {
        if entry.type_id == char_type {
            entry_paths
                .entry(entry.id.as_str())
                .or_insert(entry.path.as_str());
        }
    }

    let mut accums: Vec<CharAccum> = Vec::new();
    let mut idx_by_id: BTreeMap<String, usize> = BTreeMap::new();

    for ch in &project.characters {
        if idx_by_id.contains_key(&ch.id) {
            continue;
        }
        let idx = accums.len();
        idx_by_id.insert(ch.id.clone(), idx);
        accums.push(CharAccum {
            id: ch.id.clone(),
            name: ch.name.clone(),
            registered: true,
            entry_path: entry_paths.get(ch.id.as_str()).map(|p| (*p).to_owned()),
            total_lines: 0,
            total_shows: 0,
            scenes_seen: 0,
            first_scene: None,
            by_chapter: BTreeMap::new(),
        });
    }

    let mut total_lines = 0usize;
    for scene in &ir.scenes {
        let mut say_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut show_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut participants: Vec<String> = Vec::new();
        let mut participant_set: BTreeSet<String> = BTreeSet::new();
        let mut chapter_dialogues = 0usize;
        count_scene_ops(
            &scene.ops,
            &mut say_counts,
            &mut show_counts,
            &mut participants,
            &mut participant_set,
            &mut chapter_dialogues,
        );
        total_lines += chapter_dialogues;
        *chapter_dialogue_counts
            .entry(scene.file.as_str())
            .or_insert(0) += chapter_dialogues;

        for cid in participants {
            let lines = say_counts.get(&cid).copied().unwrap_or(0);
            let shows = show_counts.get(&cid).copied().unwrap_or(0);
            let idx = match idx_by_id.get(&cid).copied() {
                Some(i) => i,
                None => {
                    let i = accums.len();
                    idx_by_id.insert(cid.clone(), i);
                    accums.push(CharAccum {
                        id: cid.clone(),
                        name: cid.clone(),
                        registered: false,
                        entry_path: None,
                        total_lines: 0,
                        total_shows: 0,
                        scenes_seen: 0,
                        first_scene: None,
                        by_chapter: BTreeMap::new(),
                    });
                    i
                }
            };
            if let Some(acc) = accums.get_mut(idx) {
                acc.total_lines += lines;
                acc.total_shows += shows;
                if acc.first_scene.is_none() {
                    acc.first_scene = Some(scene.id.clone());
                }
                acc.scenes_seen += 1;
                acc.by_chapter
                    .entry(scene.file.clone())
                    .or_default()
                    .push(RawSceneHit {
                        scene_id: scene.id.clone(),
                        title: scene.title.clone(),
                        route: scene.meta.route.clone(),
                        lines,
                        shows,
                    });
            }
        }
    }

    let mut max_cell_lines = 0usize;
    let characters: Vec<AppearanceCharacter> = accums
        .into_iter()
        .map(|mut acc| {
            let mut cells = Vec::new();
            for ch_file in chapter_order {
                let Some(hits) = acc.by_chapter.remove(ch_file) else {
                    continue;
                };
                let mut cell_lines = 0usize;
                let mut cell_shows = 0usize;
                let mut scene_hits = Vec::with_capacity(hits.len());
                for hit in hits {
                    cell_lines += hit.lines;
                    cell_shows += hit.shows;
                    scene_hits.push(AppearanceSceneHit {
                        scene_id: hit.scene_id,
                        title: hit.title,
                        route: hit.route,
                        lines: hit.lines,
                        shows: hit.shows,
                    });
                }
                if cell_lines > max_cell_lines {
                    max_cell_lines = cell_lines;
                }
                cells.push(AppearanceCell {
                    chapter: ch_file.clone(),
                    lines: cell_lines,
                    shows: cell_shows,
                    scenes: scene_hits,
                });
            }
            AppearanceCharacter {
                id: acc.id,
                name: acc.name,
                registered: acc.registered,
                entry_path: acc.entry_path,
                total_lines: acc.total_lines,
                total_shows: acc.total_shows,
                scene_count: acc.scenes_seen,
                first_scene: acc.first_scene,
                cells,
            }
        })
        .collect();

    AppearanceMatrix {
        characters,
        total_lines,
        max_cell_lines,
    }
}

// ---- 2. 伏線タイムライン実装 ----

/// `playthrough.rs` / `bible.rs`（W704・W806）と同じ正規化規則（空白トリムせず非空のみ）で参照 ID を集める。
fn ordered_ref_values(value: Option<&serde_json::Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    match value {
        Some(serde_json::Value::Array(items)) => {
            for item in items {
                if let Some(s) = scalar_text(item)
                    && !s.is_empty()
                    && seen.insert(s.clone())
                {
                    out.push(s);
                }
            }
        }
        Some(other) => {
            if let Some(s) = scalar_text(other)
                && !s.is_empty()
                && seen.insert(s.clone())
            {
                out.push(s);
            }
        }
        None => {}
    }
    out
}

fn make_pin(
    scene_id: String,
    scene_order: &BTreeMap<&str, usize>,
    scene_by_id: &BTreeMap<&str, &IrScene>,
) -> ForeshadowPin {
    match (
        scene_order.get(scene_id.as_str()).copied(),
        scene_by_id.get(scene_id.as_str()).copied(),
    ) {
        (Some(order), Some(scene)) => ForeshadowPin {
            scene_id,
            exists: true,
            order: Some(order),
            title: Some(scene.title.clone()),
            file: Some(scene.file.clone()),
            route: scene.meta.route.clone(),
        },
        _ => ForeshadowPin {
            scene_id,
            exists: false,
            order: None,
            title: None,
            file: None,
            route: None,
        },
    }
}

fn build_foreshadows(
    project: &Project,
    total_scenes: usize,
    scene_order: &BTreeMap<&str, usize>,
    scene_by_id: &BTreeMap<&str, &IrScene>,
    exploration: &Exploration<'_>,
) -> ForeshadowTimeline {
    let char_type = project.bible.character_type();
    let char_info: BTreeMap<&str, (&str, Option<&str>)> = project
        .characters
        .iter()
        .map(|c| {
            let path = project
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == char_type && e.id == c.id)
                .map(|e| e.path.as_str());
            (c.id.as_str(), (c.name.as_str(), path))
        })
        .collect();

    let mut items = Vec::new();
    for entry in &project.bible.entries {
        if entry.type_id != FORESHADOW_TYPE {
            continue;
        }
        let name = entry
            .fields
            .get("name")
            .and_then(scalar_text)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| entry.id.clone());
        let hint = entry
            .fields
            .get("hint")
            .and_then(scalar_text)
            .unwrap_or_default();
        let truth = entry
            .fields
            .get("truth")
            .and_then(scalar_text)
            .unwrap_or_default();
        let related: Vec<ForeshadowRelated> = ordered_ref_values(entry.fields.get("related"))
            .into_iter()
            .map(|id| match char_info.get(id.as_str()).copied() {
                Some((cname, path)) => ForeshadowRelated {
                    id,
                    name: cname.to_owned(),
                    entry_path: path.map(str::to_owned),
                },
                None => ForeshadowRelated {
                    name: id.clone(),
                    id,
                    entry_path: None,
                },
            })
            .collect();

        let mut setups: Vec<ForeshadowPin> = ordered_ref_values(entry.fields.get("setup"))
            .into_iter()
            .map(|id| make_pin(id, scene_order, scene_by_id))
            .collect();
        setups.sort_by_key(|p| (p.order.is_none(), p.order.unwrap_or(usize::MAX)));

        let mut payoffs: Vec<ForeshadowPin> = ordered_ref_values(entry.fields.get("payoff"))
            .into_iter()
            .map(|id| make_pin(id, scene_order, scene_by_id))
            .collect();
        payoffs.sort_by_key(|p| (p.order.is_none(), p.order.unwrap_or(usize::MAX)));

        let has_broken = setups.iter().any(|p| !p.exists) || payoffs.iter().any(|p| !p.exists);
        let min_setup = setups.iter().filter_map(|p| p.order).min();
        let min_payoff = payoffs.iter().filter_map(|p| p.order).min();
        let max_payoff = payoffs.iter().filter_map(|p| p.order).max();

        let status = if setups.is_empty() && payoffs.is_empty() {
            ForeshadowStatus::Empty
        } else if has_broken {
            ForeshadowStatus::BrokenRef
        } else if payoffs.is_empty() {
            ForeshadowStatus::Unpaid
        } else if setups.is_empty() {
            ForeshadowStatus::NoSetup
        } else if let (Some(s), Some(p)) = (min_setup, min_payoff) {
            if p < s {
                ForeshadowStatus::OutOfOrder
            } else {
                ForeshadowStatus::Resolved
            }
        } else {
            ForeshadowStatus::BrokenRef
        };

        let span_scenes = match (min_setup, max_payoff) {
            (Some(s), Some(p)) if p >= s => Some(p - s),
            _ => None,
        };

        let valid_setups: BTreeSet<&str> = setups
            .iter()
            .filter(|p| p.exists)
            .map(|p| p.scene_id.as_str())
            .collect();
        let valid_payoffs: BTreeSet<&str> = payoffs
            .iter()
            .filter(|p| p.exists)
            .map(|p| p.scene_id.as_str())
            .collect();
        let bypass_example = if !valid_setups.is_empty() && !valid_payoffs.is_empty() {
            exploration.bypass(&valid_setups, &valid_payoffs)
        } else {
            None
        };
        let bypassable = bypass_example.is_some();

        items.push(ForeshadowItem {
            id: entry.id.clone(),
            path: entry.path.clone(),
            name,
            hint,
            truth,
            related,
            setups,
            payoffs,
            status,
            span_scenes,
            bypassable,
            bypass_example,
        });
    }

    ForeshadowTimeline {
        items,
        total_scenes,
        complete: exploration.limit.is_none(),
        limit: exploration.limit.clone(),
    }
}

// ---- 3. 経路探索・ルート／エンディング別変数推移実装 ----

#[derive(Debug, Clone)]
enum SegEvent<'a> {
    Enter(&'a str),
    /// `@戻る` で呼び出し元シーンへ復帰した記録（`seg.scenes` には入れずバイパス判定を保ちつつ `scene_step` を合わせる）。
    Return(&'a str),
    Assign {
        scene: &'a str,
        span: Span,
        var: String,
        value: Value,
    },
}

fn event_bytes(var: &str, value: &Value) -> usize {
    let val_bytes = match value {
        Value::Str(s) => s.len(),
        Value::Int(_) | Value::Bool(_) => 8,
    };
    var.len().saturating_add(val_bytes).saturating_add(32)
}

struct Segment<'a> {
    from: Option<usize>,
    prev: Option<usize>,
    label: Option<String>,
    events: Vec<SegEvent<'a>>,
    scenes: Vec<&'a str>,
    to: Option<usize>,
    depth: usize,
    truncated_events: bool,
}

struct Start {
    vars: Variables,
    origin: Option<usize>,
    root: Option<usize>,
    depth: usize,
}

struct TraceRecorder<'a> {
    events: Vec<SegEvent<'a>>,
    scenes: Vec<&'a str>,
    endings: Vec<(&'a str, String, Variables)>,
    total_events: usize,
    total_bytes: usize,
    budget_hit: bool,
}

impl<'a> TraceRecorder<'a> {
    fn try_push_event(&mut self, event: SegEvent<'a>, bytes: usize) {
        if self.budget_hit {
            return;
        }
        if self.total_events >= MAX_TOTAL_EVENTS
            || self.total_bytes.saturating_add(bytes) > MAX_EVENT_BYTES
        {
            self.budget_hit = true;
            return;
        }
        self.total_events += 1;
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.events.push(event);
    }
}

impl<'a> Observer<'a> for TraceRecorder<'a> {
    fn entered(&mut self, scene: &'a str) {
        self.scenes.push(scene);
        self.try_push_event(SegEvent::Enter(scene), 16);
    }

    fn returned(&mut self, scene: &'a str) {
        self.try_push_event(SegEvent::Return(scene), 16);
    }

    fn assigned_at(&mut self, scene: &'a str, span: Span, var: &str, value: &Value) {
        let bytes = event_bytes(var, value);
        self.try_push_event(
            SegEvent::Assign {
                scene,
                span,
                var: var.to_owned(),
                value: value.clone(),
            },
            bytes,
        );
    }

    fn ending(&mut self, scene: &'a str, id: Option<&'a str>, vars: &Variables) {
        if let Some(id) = id {
            self.endings.push((scene, id.to_owned(), vars.clone()));
        }
    }
}

struct Pending<'a> {
    machine: Machine<'a>,
    from: Option<usize>,
    prev: Option<usize>,
    label: Option<String>,
    depth: usize,
}

/// ルート代表経路の候補。`event_end` はそのルートの最後のイベント直後（他ルートへの逸脱を切り捨てる境界）。
#[derive(Debug, Clone, Copy)]
struct RoutePick {
    ending: bool,
    max_order: usize,
    progress: usize,
    segment: usize,
    event_end: usize,
}

/// エンディング代表経路の候補（選択肢の数が最小の経路を優先）。
#[derive(Debug, Clone, Copy)]
struct EndingPick {
    depth: usize,
    segment: usize,
}

struct Exploration<'a> {
    segments: Vec<Segment<'a>>,
    found_by: Vec<usize>,
    outgoing: BTreeMap<Option<usize>, Vec<usize>>,
    starts: Vec<Start>,
    replay: BTreeMap<usize, usize>,
    /// エンディングID -> 最短到達区間。
    ending_segments: BTreeMap<String, EndingPick>,
    /// ルート名 -> 代表区間＋ルート終端イベント位置。
    route_segments: BTreeMap<String, RoutePick>,
    /// 探索上限に当たった理由。
    limit: Option<String>,
}

impl<'a> Exploration<'a> {
    /// 仕込みを通らずに回収へ着ける経路（`playthrough::Explorer::bypass` と同じ規則）。
    fn bypass(&self, setups: &BTreeSet<&str>, payoffs: &BTreeSet<&str>) -> Option<Vec<String>> {
        let root = self.starts.first().and_then(|s| s.root)?;
        let mut visited_states = BTreeSet::new();
        let mut visited_starts = BTreeSet::from([0usize]);
        let mut parent: BTreeMap<usize, (usize, bool)> = BTreeMap::new();
        let mut queue = VecDeque::from([root]);
        while let Some(index) = queue.pop_front() {
            let Some(seg) = self.segments.get(index) else {
                continue;
            };
            let mut covered = false;
            for scene in &seg.scenes {
                if setups.contains(scene) {
                    covered = true;
                    break;
                }
                if payoffs.contains(scene) {
                    let mut labels = Vec::new();
                    let mut at = Some(index);
                    let mut guard = 0usize;
                    while let Some(i) = at {
                        guard += 1;
                        if guard > self.segments.len() + 1 {
                            break;
                        }
                        if let Some(label) = self.segments.get(i).and_then(|s| s.label.as_ref()) {
                            labels.push(label.clone());
                        }
                        at = parent.get(&i).map(|&(p, is_replay)| {
                            if is_replay {
                                labels.push(REPLAY_MARK.to_owned());
                            }
                            p
                        });
                    }
                    labels.reverse();
                    return Some(labels);
                }
            }
            if covered {
                continue;
            }
            if let Some(to) = seg.to
                && visited_states.insert(to)
            {
                for &next in self.outgoing.get(&Some(to)).into_iter().flatten() {
                    parent.entry(next).or_insert((index, false));
                    queue.push_back(next);
                }
            }
            if let Some(&start) = self.replay.get(&index)
                && visited_starts.insert(start)
                && let Some(next) = self.starts.get(start).and_then(|s| s.root)
            {
                parent.entry(next).or_insert((index, true));
                queue.push_back(next);
            }
        }
        None
    }

    /// 区間 `segment` までの区間列（根から順）と周回境界を返す。
    fn chain(&self, segment: usize) -> Vec<(usize, bool)> {
        let mut chain = Vec::new();
        let mut at = Some(segment);
        let mut steps = 0usize;
        while let Some(idx) = at {
            steps += 1;
            if steps > self.segments.len() + 1 {
                break;
            }
            let Some(seg) = self.segments.get(idx) else {
                break;
            };
            let is_replay_start = seg.from.is_none() && seg.prev.is_some();
            chain.push((idx, is_replay_start));
            at = match (seg.from, seg.prev) {
                (Some(state), _) => self.found_by.get(state).copied(),
                (None, Some(prev)) => Some(prev),
                (None, None) => None,
            };
        }
        chain.reverse();
        chain
    }
}

/// 1 区間の中で各ルートに属する最終イベント位置・最大シーン順・エンディング有無を解析し、`route_segments` を更新する。
#[allow(clippy::too_many_arguments)]
fn update_route_picks<'a>(
    route_segments: &mut BTreeMap<String, RoutePick>,
    scene_route: &BTreeMap<&'a str, Option<&'a str>>,
    scene_order: &BTreeMap<&'a str, usize>,
    segment: usize,
    segment_depth: usize,
    start_scene: &'a str,
    is_continuation: bool,
    events: &[SegEvent<'a>],
    endings: &[(&'a str, String, Variables)],
) {
    // 各ルートについて (max_order, last_event_end, has_ending, event_count_in_route) を集める。
    struct SegRouteStat {
        max_order: usize,
        event_end: usize,
        ending: bool,
        hits: usize,
    }
    let mut stats: BTreeMap<&str, SegRouteStat> = BTreeMap::new();
    let mut touch = |sc: &str, event_end: usize, is_ending: bool| {
        let Some(Some(route)) = scene_route.get(sc).copied() else {
            return;
        };
        if route.is_empty() {
            return;
        }
        let order = scene_order.get(sc).copied().unwrap_or(0);
        let entry = stats.entry(route).or_insert(SegRouteStat {
            max_order: order,
            event_end,
            ending: false,
            hits: 0,
        });
        if order > entry.max_order {
            entry.max_order = order;
        }
        if event_end > entry.event_end {
            entry.event_end = event_end;
        }
        entry.ending |= is_ending;
        entry.hits += 1;
    };

    // 選択肢直後の継続区間は、選択を行ったシーン（start_scene）の中で動き始める。
    if is_continuation && (!events.is_empty() || !endings.is_empty()) {
        touch(start_scene, 0, false);
    }

    let mut current_scene = start_scene;
    for (idx, ev) in events.iter().enumerate() {
        match ev {
            SegEvent::Enter(sc) | SegEvent::Return(sc) => {
                current_scene = sc;
                touch(sc, idx + 1, false);
            }
            SegEvent::Assign { scene, .. } => {
                current_scene = scene;
                touch(scene, idx + 1, false);
            }
        }
    }
    for (end_scene, _, _) in endings {
        touch(end_scene, events.len(), true);
        let _ = current_scene;
    }

    for (route, st) in stats {
        // 選択肢を超えて同シーン内でさらに進んだ区間（segment_depth や hits が増えた区間）を優先する。
        let progress = segment_depth.saturating_mul(1_000).saturating_add(st.hits);
        let replace = match route_segments.get(route) {
            None => true,
            Some(cur) => {
                (st.ending && !cur.ending)
                    || (st.ending == cur.ending && st.max_order > cur.max_order)
                    || (st.ending == cur.ending
                        && st.max_order == cur.max_order
                        && progress > cur.progress)
            }
        };
        if replace {
            route_segments.insert(
                route.to_owned(),
                RoutePick {
                    ending: st.ending,
                    max_order: st.max_order,
                    progress,
                    segment,
                    event_end: st.event_end,
                },
            );
        }
    }
}

fn explore_paths<'a>(
    project: &'a Project,
    ir: &'a Ir,
    scene_order: &BTreeMap<&'a str, usize>,
    scene_by_id: &BTreeMap<&'a str, &'a IrScene>,
) -> Exploration<'a> {
    let scene_route: BTreeMap<&str, Option<&str>> = scene_by_id
        .iter()
        .map(|(&id, s)| (id, s.meta.route.as_deref()))
        .collect();
    let start = ir
        .start_scene
        .as_deref()
        .filter(|s| scene_order.contains_key(s))
        .or_else(|| ir.scenes.first().map(|s| s.id.as_str()));

    let relevant = relevant_variables(ir);
    let persistent_all: BTreeSet<String> = project
        .variables
        .iter()
        .filter(|v| v.scope.as_deref() == Some("persistent"))
        .map(|v| v.key.clone())
        .collect();
    let persistent: BTreeSet<String> = persistent_all
        .iter()
        .filter(|k| relevant.contains(*k))
        .cloned()
        .collect();

    let searcher = Searcher {
        ir,
        project,
        target: None,
    };

    let mut states: BTreeMap<Key, usize> = BTreeMap::new();
    let mut found_by: Vec<usize> = Vec::new();
    let mut segments: Vec<Segment<'a>> = Vec::new();
    let mut outgoing: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
    let mut starts: Vec<Start> = vec![Start {
        vars: initial_variables(project, &BTreeMap::new()),
        origin: None,
        root: None,
        depth: 0,
    }];
    let mut start_of: BTreeMap<Vec<(String, Value)>, usize> = BTreeMap::new();
    let mut replay: BTreeMap<usize, usize> = BTreeMap::new();
    let mut ending_segments: BTreeMap<String, EndingPick> = BTreeMap::new();
    let mut route_segments: BTreeMap<String, RoutePick> = BTreeMap::new();
    let mut limit: Option<String> = None;
    let mut total_events = 0usize;
    let mut total_bytes = 0usize;

    let persistent_values = |vars: &Variables| -> Vec<(String, Value)> {
        vars.iter()
            .filter(|(k, _)| persistent.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };

    if let Some(start_id) = start {
        let kept = starts
            .first()
            .map(|s| persistent_values(&s.vars))
            .unwrap_or_default();
        start_of.insert(kept, 0);

        let mut next_start = 0usize;
        while next_start < starts.len() {
            if limit.is_some() {
                break;
            }
            let (start_vars, origin, start_depth) = match starts.get(next_start) {
                Some(s) => (s.vars.clone(), s.origin, s.depth),
                None => break,
            };
            let mut first = Machine {
                scene: "",
                frames: Vec::new(),
                calls: Vec::new(),
                vars: start_vars,
                steps: Vec::new(),
            };
            if !searcher.enter(&mut first, start_id) {
                break;
            }
            if let Some(s) = starts.get_mut(next_start) {
                s.root = Some(segments.len());
            }
            let mut queue = VecDeque::from([Pending {
                machine: first,
                from: None,
                prev: origin,
                label: None,
                depth: start_depth,
            }]);

            while let Some(pending) = queue.pop_front() {
                if limit.is_some() {
                    break;
                }
                let start_scene = pending.machine.scene;
                let is_continuation = pending.from.is_some();
                let seg_depth = pending.depth;
                let mut recorder = TraceRecorder {
                    events: if !is_continuation {
                        vec![SegEvent::Enter(start_scene)]
                    } else {
                        Vec::new()
                    },
                    scenes: if !is_continuation {
                        vec![start_scene]
                    } else {
                        Vec::new()
                    },
                    endings: Vec::new(),
                    total_events,
                    total_bytes,
                    budget_hit: false,
                };
                if !is_continuation {
                    recorder.total_events = recorder.total_events.saturating_add(1);
                }
                let outcome = searcher.run(pending.machine, &mut recorder);
                total_events = recorder.total_events;
                total_bytes = recorder.total_bytes;
                let budget_hit = recorder.budget_hit;
                let TraceRecorder {
                    events,
                    scenes,
                    endings,
                    ..
                } = recorder;
                let segment = segments.len();

                update_route_picks(
                    &mut route_segments,
                    &scene_route,
                    scene_order,
                    segment,
                    seg_depth,
                    start_scene,
                    is_continuation,
                    &events,
                    &endings,
                );

                segments.push(Segment {
                    from: pending.from,
                    prev: pending.prev,
                    label: pending.label,
                    events,
                    scenes,
                    to: None,
                    depth: seg_depth,
                    truncated_events: budget_hit,
                });
                outgoing.entry(pending.from).or_default().push(segment);

                for (_, end_id, vars) in endings {
                    let replace_end = match ending_segments.get(&end_id) {
                        None => true,
                        Some(cur) => seg_depth < cur.depth,
                    };
                    if replace_end {
                        ending_segments.insert(
                            end_id,
                            EndingPick {
                                depth: seg_depth,
                                segment,
                            },
                        );
                    }
                    // 永続変数があれば周回を積む。
                    let kept = persistent_values(&vars);
                    if !kept.is_empty() {
                        if let Some(&idx) = start_of.get(&kept) {
                            replay.insert(segment, idx);
                        } else if starts.len() < MAX_STARTS {
                            if let Some(base) = starts.first() {
                                let mut next_vars = base.vars.clone();
                                next_vars.extend(
                                    vars.iter()
                                        .filter(|(k, _)| persistent_all.contains(*k))
                                        .map(|(k, v)| (k.clone(), v.clone())),
                                );
                                let idx = starts.len();
                                starts.push(Start {
                                    vars: next_vars,
                                    origin: Some(segment),
                                    root: None,
                                    depth: seg_depth.saturating_add(1),
                                });
                                start_of.insert(kept, idx);
                                replay.insert(segment, idx);
                            }
                        } else {
                            limit.get_or_insert_with(|| {
                                format!(
                                    "永続変数の組み合わせが多すぎるため、{MAX_STARTS} 周までで探索を打ち切りました"
                                )
                            });
                        }
                    }
                }

                if budget_hit {
                    limit.get_or_insert_with(|| {
                        "変数変化の履歴が多すぎるため、探索を途中で打ち切りました".to_owned()
                    });
                    break;
                }

                match outcome {
                    Outcome::Choice(m, _span, options) => {
                        let key = m.key(&relevant);
                        let (state, is_new) = match states.get(&key) {
                            Some(&s) => (s, false),
                            None => {
                                if states.len() >= MAX_STATES {
                                    limit = Some(format!(
                                        "経路の分岐が多すぎるため、{MAX_STATES} 状態で探索を打ち切りました"
                                    ));
                                    break;
                                }
                                let s = states.len();
                                states.insert(key, s);
                                found_by.push(segment);
                                (s, true)
                            }
                        };
                        if let Some(seg) = segments.get_mut(segment) {
                            seg.to = Some(state);
                        }
                        if !is_new {
                            continue;
                        }
                        for option in options {
                            if option.cond_text.is_some()
                                && !condition(option.cond.as_ref(), &m.vars)
                            {
                                continue;
                            }
                            let mut next = m.clone();
                            next.frames.push(Frame {
                                ops: &option.body,
                                index: 0,
                                after: option.jump.as_deref(),
                            });
                            queue.push_back(Pending {
                                machine: next,
                                from: Some(state),
                                prev: None,
                                label: Some(plain_text(&option.text)),
                                depth: seg_depth.saturating_add(1),
                            });
                        }
                    }
                    Outcome::End(EndReason::StepLimit) => {
                        limit.get_or_insert_with(|| {
                            "選択肢間の命令数が上限に達した経路があるため、探索を途中で打ち切りました"
                                .to_owned()
                        });
                    }
                    Outcome::End(EndReason::CallDepth) => {
                        limit.get_or_insert_with(|| {
                            format!(
                                "@呼出 の深さが {MAX_CALL_DEPTH} 段を超えた経路があるため、探索を途中で打ち切りました"
                            )
                        });
                    }
                    Outcome::End(_) | Outcome::Reached(_) => {}
                }
            }
            next_start += 1;
        }
    }

    Exploration {
        segments,
        found_by,
        outgoing,
        starts,
        replay,
        ending_segments,
        route_segments,
        limit,
    }
}

/// 本文中の `@エンディング` ID を登場順で集める。
fn collect_ending_ids(ir: &Ir) -> Vec<String> {
    fn walk(ops: &[Op], out: &mut Vec<String>, seen: &mut BTreeSet<String>) {
        for op in ops {
            match op {
                Op::Ending { id: Some(id), .. } => {
                    if seen.insert(id.clone()) {
                        out.push(id.clone());
                    }
                }
                Op::Choice { options, .. } => {
                    for opt in options {
                        walk(&opt.body, out, seen);
                    }
                }
                Op::If {
                    branches,
                    else_body,
                    ..
                } => {
                    for branch in branches {
                        walk(&branch.body, out, seen);
                    }
                    if let Some(body) = else_body {
                        walk(body, out, seen);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for scene in &ir.scenes {
        walk(&scene.ops, &mut out, &mut seen);
    }
    out
}

struct TrackMeta {
    id: String,
    kind: TrackKind,
    label: String,
}

fn reconstruct_track(
    project: &Project,
    scene_by_id: &BTreeMap<&str, &IrScene>,
    exploration: &Exploration<'_>,
    meta: TrackMeta,
    segment_and_cutoff: Option<(usize, Option<usize>)>,
    persistent_all: &BTreeSet<String>,
) -> VariableTrack {
    let TrackMeta { id, kind, label } = meta;
    let base_vars = initial_variables(project, &BTreeMap::new());
    let Some((segment, final_event_cutoff)) = segment_and_cutoff else {
        return VariableTrack {
            id,
            kind,
            label,
            reached: false,
            choices: Vec::new(),
            scenes: Vec::new(),
            changes: Vec::new(),
            replay_resets: Vec::new(),
            final_values: base_vars,
            truncated: false,
        };
    };

    let chain = exploration.chain(segment);
    let chain_len = chain.len();
    let mut vars = base_vars.clone();
    let mut choices = Vec::new();
    let mut scenes: Vec<TrackScene> = Vec::new();
    let mut changes: Vec<TrackVarChange> = Vec::new();
    let mut replay_resets: Vec<ReplayReset> = Vec::new();
    let mut truncated = false;
    let mut scenes_truncated = false;

    for (pos, (seg_idx, is_replay_start)) in chain.into_iter().enumerate() {
        if is_replay_start {
            choices.push(REPLAY_MARK.to_owned());
            // 周回開始時は永続変数のみ引き継ぎ、通常変数を初期値へ戻す。
            let mut next = base_vars.clone();
            for (k, v) in &vars {
                if persistent_all.contains(k) {
                    next.insert(k.clone(), v.clone());
                }
            }
            vars = next;
            if !scenes_truncated {
                replay_resets.push(ReplayReset {
                    scene_step: scenes.len(),
                    values: vars.clone(),
                });
            }
        }
        let Some(seg) = exploration.segments.get(seg_idx) else {
            continue;
        };
        let _ = seg.depth;
        if seg.truncated_events {
            truncated = true;
        }
        if let Some(lbl) = &seg.label {
            choices.push(lbl.clone());
        }
        let is_last = pos + 1 == chain_len;
        let event_slice = if is_last {
            if let Some(cutoff) = final_event_cutoff {
                seg.events
                    .get(..cutoff.min(seg.events.len()))
                    .unwrap_or(&seg.events)
            } else {
                &seg.events
            }
        } else {
            &seg.events
        };

        for event in event_slice {
            match event {
                SegEvent::Enter(sc_id) | SegEvent::Return(sc_id) => {
                    if scenes.len() >= MAX_TRACK_ITEMS {
                        truncated = true;
                        scenes_truncated = true;
                        continue;
                    }
                    let (title, file, route) = match scene_by_id.get(sc_id).copied() {
                        Some(sc) => (sc.title.clone(), sc.file.clone(), sc.meta.route.clone()),
                        None => ((*sc_id).to_owned(), String::new(), None),
                    };
                    scenes.push(TrackScene {
                        step: scenes.len(),
                        scene_id: (*sc_id).to_owned(),
                        title,
                        file,
                        route,
                    });
                }
                SegEvent::Assign {
                    scene,
                    span,
                    var,
                    value,
                } => {
                    let before = vars.get(var).cloned();
                    vars.insert(var.clone(), value.clone());
                    // シーン履歴が上限で打ち切られた後の変化は不正な scene_step になるため記録せず final_values のみ更新する。
                    if scenes_truncated || changes.len() >= MAX_TRACK_ITEMS {
                        truncated = true;
                        continue;
                    }
                    let scene_step = scenes.len().saturating_sub(1);
                    let file = scene_by_id
                        .get(scene)
                        .map(|s| s.file.clone())
                        .unwrap_or_default();
                    changes.push(TrackVarChange {
                        scene_step,
                        scene_id: (*scene).to_owned(),
                        file,
                        span: *span,
                        var: var.clone(),
                        before,
                        after: value.clone(),
                    });
                }
            }
        }
    }

    VariableTrack {
        id,
        kind,
        label,
        reached: true,
        choices,
        scenes,
        changes,
        replay_resets,
        final_values: vars,
        truncated,
    }
}

fn build_variables(
    project: &Project,
    ir: &Ir,
    routes: &[String],
    scene_by_id: &BTreeMap<&str, &IrScene>,
    ending_names: &BTreeMap<String, String>,
    exploration: &Exploration<'_>,
) -> VariableOverview {
    let initial = initial_variables(project, &BTreeMap::new());
    let persistent_all: BTreeSet<String> = project
        .variables
        .iter()
        .filter(|v| v.scope.as_deref() == Some("persistent"))
        .map(|v| v.key.clone())
        .collect();

    let mut tracks = Vec::new();

    // エンディング別経路。
    let ending_ids = collect_ending_ids(ir);
    for eid in &ending_ids {
        let label = match ending_names.get(eid) {
            Some(name) if name != eid => format!("{name}（{eid}）"),
            _ => eid.clone(),
        };
        let seg = exploration
            .ending_segments
            .get(eid)
            .map(|p| (p.segment, None));
        tracks.push(reconstruct_track(
            project,
            scene_by_id,
            exploration,
            TrackMeta {
                id: format!("ending:{eid}"),
                kind: TrackKind::Ending,
                label,
            },
            seg,
            &persistent_all,
        ));
    }

    // ルート別経路（対象ルートの最後のイベント位置で打ち切り、別ルートへの逸脱を混ぜない）。
    for route in routes {
        let seg = exploration
            .route_segments
            .get(route)
            .map(|p| (p.segment, Some(p.event_end)));
        tracks.push(reconstruct_track(
            project,
            scene_by_id,
            exploration,
            TrackMeta {
                id: format!("route:{route}"),
                kind: TrackKind::Route,
                label: route.clone(),
            },
            seg,
            &persistent_all,
        ));
    }

    // 変数メタ情報（宣言済み変数は重複キーを除き、未宣言だが経路上で書かれた変数も補完）。
    let mut variables: Vec<OverviewVariable> = Vec::new();
    let mut seen_vars: BTreeSet<String> = BTreeSet::new();
    for decl in &project.variables {
        if !seen_vars.insert(decl.key.clone()) {
            continue;
        }
        variables.push(OverviewVariable {
            key: decl.key.clone(),
            ty: decl.ty.name().to_owned(),
            declared: true,
            scope: decl.scope.clone(),
            initial: initial.get(&decl.key).cloned(),
            range: decl.range,
            desc: decl.desc.clone(),
        });
    }
    for track in &tracks {
        for ch in &track.changes {
            if seen_vars.insert(ch.var.clone()) {
                let ty = match ch.after {
                    Value::Int(_) => "int",
                    Value::Bool(_) => "bool",
                    Value::Str(_) => "string",
                };
                variables.push(OverviewVariable {
                    key: ch.var.clone(),
                    ty: ty.to_owned(),
                    declared: false,
                    scope: None,
                    initial: None,
                    range: None,
                    desc: None,
                });
            }
        }
    }

    VariableOverview {
        complete: exploration.limit.is_none(),
        limit: exploration.limit.clone(),
        variables,
        tracks,
    }
}
