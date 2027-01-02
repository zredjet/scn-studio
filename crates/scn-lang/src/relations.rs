//! キャラクター相関図（T5-14、D100）：設定DBのキャラクターと `relationship` エントリ、キャラ間の
//! `ref<character>` 参照、本文の同一シーン共演関係から相関図データを導出する。
//!
//! 独自 DB は持たず、`Project`・`Ir`・`Index`・素材カタログから都度組み立てる。手動配置座標は
//! `layout.json` の `relation` キーで永続化する。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use crate::assets::{asset_file_in_root, catalog_files};
use crate::bible::{FieldType, scalar_text};
use crate::index::Index;
use crate::ir::{Ir, Op};
use crate::project::{Entry, EntryType, Project};

/// 標準の `relationship` 型 ID。
pub const RELATIONSHIP_TYPE: &str = "relationship";

/// `relationship.yaml` が未定義の作品でも新規作成フォームへ出せる標準の関係種別。
const DEFAULT_RELATIONSHIP_KINDS: [&str; 14] = [
    "家族",
    "恋人",
    "片思い",
    "幼なじみ",
    "友人",
    "親友",
    "仲間",
    "師弟",
    "上司と部下",
    "ライバル",
    "敵対",
    "主従",
    "契約",
    "その他",
];

/// 立ち絵サムネイルとして優先して探す表情名。
const PREFERRED_PORTRAITS: [&str; 7] =
    ["通常", "標準", "普通", "default", "normal", "微笑", "笑顔"];

/// ラスター画像として許可する拡張子（SVG 等のスクリプト内蔵形式は除外）。
const RASTER_IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "avif"];

/// 共演エッジの最大件数（大規模作品での二乗爆発・メモリ肥大防止）。
const MAX_CO_APPEARANCE_EDGES: usize = 500;
/// 1 共演エッジあたりに返す代表シーン数の上限。
const MAX_CO_SCENES_PER_EDGE: usize = 50;
/// 1 キャラノードあたりに返す登場シーン数の上限。
const MAX_NODE_SCENES: usize = 100;

/// 相関図全体のデータ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationGraph {
    pub character_type_id: String,
    /// 作品に存在する関係型 ID（無ければ `None`）。
    pub relationship_type_id: Option<String>,
    /// 関係の種類の選択肢（型の定義があればその選択肢、無ければ標準14種）。
    pub relationship_kinds: Vec<String>,
    /// 関係型にすでに存在する全エントリ ID（不完全な関係も含む。新規作成時の重複回避用）。
    pub existing_relationship_ids: Vec<String>,
    pub nodes: Vec<RelationNode>,
    pub edges: Vec<RelationEdge>,
    /// 共演エッジが上限件数で省略されたか。
    pub co_appearance_truncated: bool,
    /// 参照先不明などで図に出せなかった関係・参照エントリの注意。
    pub warnings: Vec<RelationWarning>,
}

/// キャラクターノード。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationNode {
    pub id: String,
    pub path: String,
    pub name: String,
    pub role: Option<String>,
    /// 代表立ち絵の絶対パス（`assets/` 配下の実在ラスター画像のみ。マジックバイト検証済）。
    pub portrait: Option<String>,
    pub scene_count: usize,
    pub line_count: usize,
    /// `relationship` エッジの本数。
    pub relation_count: usize,
    /// 登場シーン一覧（本文順・上限つき）。
    pub scenes: Vec<RelationSceneRef>,
}

/// エッジ種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationEdgeKind {
    /// `relationship` エントリ由来の明示的な関係（実線）。
    Relationship,
    /// キャラクターの `ref<character>` / `list<ref<character>>` 参照（点線）。
    Reference,
    /// 同一シーンでの共演（点線・トグル表示）。
    CoAppearance,
}

/// エッジ・ノードに紐づくシーン参照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationSceneRef {
    pub id: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    pub exists: bool,
}

/// 相関図のエッジ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationEdge {
    pub id: String,
    pub kind: RelationEdgeKind,
    pub from: String,
    pub to: String,
    /// 図上ラベル（関係の種類、参照項目名、「N シーン共演」など）。
    pub label: String,
    /// 両方向の見解（`from_view`・`to_view`）がある、または無向（共演）か。
    pub bidirectional: bool,
    /// 紐づく設定DBエントリの ID・パス・表示名（`relationship` / `reference`）。
    pub entry_id: Option<String>,
    pub entry_path: Option<String>,
    pub entry_name: Option<String>,
    /// `relationship` 型の詳細項目。
    pub relation_kind: Option<String>,
    pub from_view: Option<String>,
    pub to_view: Option<String>,
    pub start: Option<String>,
    pub change: Option<String>,
    pub secret: Option<String>,
    /// 参照エッジの元項目キー。
    pub field_key: Option<String>,
    /// 共演エッジの共演シーン数。
    pub weight: Option<usize>,
    /// 関連シーン（`relationship.scenes` または共演シーン一覧）。
    pub scenes: Vec<RelationSceneRef>,
}

/// 参照先が欠けている関係・参照エントリの通知。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationWarning {
    pub entry_id: String,
    pub entry_path: String,
    pub message: String,
}

/// 拡張子と先頭 16 バイトのマジックヘッダの両方でラスター画像（PNG/JPEG/GIF/WebP/AVIF）であることを確認する。
fn is_verified_raster_image(path: &str) -> bool {
    let ext = match Path::new(path).extension().and_then(|e| e.to_str()) {
        Some(ext)
            if RASTER_IMAGE_EXTS
                .iter()
                .any(|ok| ext.eq_ignore_ascii_case(ok)) =>
        {
            ext.to_ascii_lowercase()
        }
        _ => return false,
    };
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 16];
    let mut read = 0usize;
    while read < buf.len() {
        let Some(slice) = buf.get_mut(read..) else {
            break;
        };
        match file.read(slice) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => return false,
        }
    }
    let header = buf.get(..read).unwrap_or_default();
    match ext.as_str() {
        "png" => header.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => header.starts_with(&[0xFF, 0xD8, 0xFF]),
        "gif" => header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a"),
        "webp" => {
            header.len() >= 12
                && header.get(0..4) == Some(b"RIFF")
                && header.get(8..12) == Some(b"WEBP")
        }
        "avif" => {
            header.len() >= 12
                && header.get(4..8) == Some(b"ftyp")
                && matches!(
                    header.get(8..12),
                    Some(b"avif" | b"avis" | b"mif1" | b"msf1")
                )
        }
        _ => false,
    }
}

fn pick_portrait(root: &Path, expressions: Option<&BTreeMap<String, String>>) -> Option<String> {
    let exprs = expressions?;
    for key in PREFERRED_PORTRAITS {
        if let Some(rel) = exprs.get(key)
            && let Some(abs) = asset_file_in_root(root, rel)
            && is_verified_raster_image(&abs)
        {
            return Some(abs);
        }
    }
    for rel in exprs.values() {
        if let Some(abs) = asset_file_in_root(root, rel)
            && is_verified_raster_image(&abs)
        {
            return Some(abs);
        }
    }
    None
}

fn non_empty_field(entry: &Entry, key: &str) -> Option<String> {
    entry
        .fields
        .get(key)
        .and_then(scalar_text)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn extract_ref_ids(ty: &FieldType, value: &serde_json::Value) -> Vec<String> {
    match (ty, value) {
        (FieldType::Ref { .. }, v) => scalar_text(v)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .into_iter()
            .collect(),
        (FieldType::List { item }, serde_json::Value::Array(items)) => items
            .iter()
            .flat_map(|v| extract_ref_ids(item, v))
            .collect(),
        _ => Vec::new(),
    }
}

/// スカラーの `from` / `to` がキャラクター型（`char_type`）を参照する関係型か。
/// `list<ref<character>>` のようなリスト型は誤検出しない。
#[doc(hidden)]
pub fn is_relationship_type(ty: &EntryType, char_type: &str) -> bool {
    let is_scalar_char_ref = |key: &str| {
        ty.fields.iter().any(|f| {
            f.key == key && matches!(&f.kind, FieldType::Ref { target } if target == char_type)
        })
    };
    is_scalar_char_ref("from") && is_scalar_char_ref("to")
}

/// 1 シーン内の登場登録キャラクター ID を再帰的に集める（重複シーン ID で別ファイルと混ざるのを防ぐ）。
fn collect_scene_participants(
    ops: &[Op],
    valid_chars: &BTreeSet<&str>,
    out_chars: &mut BTreeSet<String>,
    say_counts: &mut BTreeMap<String, usize>,
) {
    for op in ops {
        match op {
            Op::Say { speaker, .. } => {
                if valid_chars.contains(speaker.as_str()) {
                    out_chars.insert(speaker.clone());
                    *say_counts.entry(speaker.clone()).or_insert(0) += 1;
                }
            }
            Op::Show { character, .. } => {
                if valid_chars.contains(character.as_str()) {
                    out_chars.insert(character.clone());
                }
            }
            Op::Choice { options, .. } => {
                for opt in options {
                    collect_scene_participants(&opt.body, valid_chars, out_chars, say_counts);
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    collect_scene_participants(&branch.body, valid_chars, out_chars, say_counts);
                }
                if let Some(body) = else_body {
                    collect_scene_participants(body, valid_chars, out_chars, say_counts);
                }
            }
            _ => {}
        }
    }
}

/// プロジェクト・IR・索引からキャラクター相関図を組み立てる。
pub fn build_relation_graph(
    project: &Project,
    ir: &Ir,
    _index: &Index,
    root: &Path,
) -> RelationGraph {
    let char_type = project.bible.character_type().to_owned();
    let catalog = catalog_files(root);

    // シーン参照表（重複 ID は先勝ち）。
    let mut scene_map: BTreeMap<&str, RelationSceneRef> = BTreeMap::new();
    for s in &ir.scenes {
        scene_map
            .entry(s.id.as_str())
            .or_insert_with(|| RelationSceneRef {
                id: s.id.clone(),
                title: s.title.clone(),
                file: s.file.clone(),
                route: s.meta.route.clone(),
                exists: true,
            });
    }

    // 1. ノード構築（設定DBのキャラクターエントリ順、重複 ID は先勝ちで採用パスを記録）。
    let mut nodes: Vec<RelationNode> = Vec::new();
    let mut node_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut accepted_char_paths: BTreeSet<&str> = BTreeSet::new();
    for entry in &project.bible.entries {
        if entry.type_id != char_type {
            continue;
        }
        if node_idx.contains_key(&entry.id) {
            continue;
        }
        let name = non_empty_field(entry, "name").unwrap_or_else(|| entry.id.clone());
        let role = non_empty_field(entry, "role")
            .or_else(|| non_empty_field(entry, "position"))
            .or_else(|| non_empty_field(entry, "summary"));
        let portrait = pick_portrait(root, catalog.expressions.get(&entry.id));
        let idx = nodes.len();
        node_idx.insert(entry.id.clone(), idx);
        accepted_char_paths.insert(entry.path.as_str());
        nodes.push(RelationNode {
            id: entry.id.clone(),
            path: entry.path.clone(),
            name,
            role,
            portrait,
            scene_count: 0,
            line_count: 0,
            relation_count: 0,
            scenes: Vec::new(),
        });
    }

    // シーン出現単位で各キャラの登場シーン・台詞数と共演ペアを集計（重複シーン ID で偽共演しない）。
    let valid_chars: BTreeSet<&str> = node_idx.keys().map(String::as_str).collect();
    let mut pair_scenes: BTreeMap<(String, String), (usize, Vec<RelationSceneRef>)> =
        BTreeMap::new();
    for scene in &ir.scenes {
        let mut participants = BTreeSet::new();
        let mut say_counts = BTreeMap::new();
        collect_scene_participants(&scene.ops, &valid_chars, &mut participants, &mut say_counts);
        let scene_ref = RelationSceneRef {
            id: scene.id.clone(),
            title: scene.title.clone(),
            file: scene.file.clone(),
            route: scene.meta.route.clone(),
            exists: true,
        };
        for cid in &participants {
            if let Some(&idx) = node_idx.get(cid)
                && let Some(node) = nodes.get_mut(idx)
            {
                node.scene_count += 1;
                node.line_count += say_counts.get(cid).copied().unwrap_or(0);
                if node.scenes.len() < MAX_NODE_SCENES {
                    node.scenes.push(scene_ref.clone());
                }
            }
        }
        let list: Vec<&String> = participants.iter().collect();
        for (i, a) in list.iter().enumerate() {
            for b in list.iter().skip(i + 1) {
                let entry = pair_scenes
                    .entry(((*a).clone(), (*b).clone()))
                    .or_insert_with(|| (0, Vec::new()));
                entry.0 += 1;
                if entry.1.len() < MAX_CO_SCENES_PER_EDGE {
                    entry.1.push(scene_ref.clone());
                }
            }
        }
    }

    // 関係型の特定と関係種別リスト（スカラー `ref<char_type>` の `from`/`to` を持つ型のみ採用）。
    let rel_type = project
        .bible
        .types
        .iter()
        .find(|t| t.id == RELATIONSHIP_TYPE && is_relationship_type(t, &char_type))
        .or_else(|| {
            project
                .bible
                .types
                .iter()
                .find(|t| is_relationship_type(t, &char_type))
        });
    let relationship_type_id = rel_type.map(|t| t.id.clone());
    let relationship_kinds: Vec<String> = rel_type
        .and_then(|t| t.fields.iter().find(|f| f.key == "kind"))
        .map(|f| f.options.clone())
        .filter(|opts| !opts.is_empty())
        .unwrap_or_else(|| {
            DEFAULT_RELATIONSHIP_KINDS
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        });

    let rel_type_ids: BTreeSet<&str> = project
        .bible
        .types
        .iter()
        .filter(|t| is_relationship_type(t, &char_type))
        .map(|t| t.id.as_str())
        .collect();
    // 関係型の定義が無いまま `bible/entries/relationship/` に置かれたエントリも読み込む。
    let has_relationship_def = project
        .bible
        .types
        .iter()
        .any(|t| t.id == RELATIONSHIP_TYPE);

    let mut existing_relationship_ids: Vec<String> = Vec::new();
    let mut seen_rel_ids: BTreeSet<String> = BTreeSet::new();
    let mut edges: Vec<RelationEdge> = Vec::new();
    let mut warnings: Vec<RelationWarning> = Vec::new();

    // 2. `relationship` エントリ由来の実線エッジ。
    for entry in &project.bible.entries {
        let is_rel_entry = rel_type_ids.contains(entry.type_id.as_str())
            || (entry.type_id == RELATIONSHIP_TYPE && !has_relationship_def);
        if !is_rel_entry {
            continue;
        }
        if seen_rel_ids.insert(entry.id.clone()) {
            existing_relationship_ids.push(entry.id.clone());
        }
        let from = non_empty_field(entry, "from");
        let to = non_empty_field(entry, "to");
        let (Some(from), Some(to)) = (from, to) else {
            warnings.push(RelationWarning {
                entry_id: entry.id.clone(),
                entry_path: entry.path.clone(),
                message: format!(
                    "{} には人物（from）と相手（to）の両方が必要です",
                    non_empty_field(entry, "name").unwrap_or_else(|| entry.id.clone())
                ),
            });
            continue;
        };
        if !node_idx.contains_key(&from) || !node_idx.contains_key(&to) {
            warnings.push(RelationWarning {
                entry_id: entry.id.clone(),
                entry_path: entry.path.clone(),
                message: format!(
                    "{} の参照先（{} → {}）に登録されていない人物があります",
                    non_empty_field(entry, "name").unwrap_or_else(|| entry.id.clone()),
                    from,
                    to
                ),
            });
            continue;
        }
        let relation_kind = non_empty_field(entry, "kind");
        let entry_name = non_empty_field(entry, "name");
        let from_view = non_empty_field(entry, "from_view");
        let to_view = non_empty_field(entry, "to_view");
        let start = non_empty_field(entry, "start");
        let change = non_empty_field(entry, "change");
        let secret = non_empty_field(entry, "secret");
        let scenes = extract_scene_refs(entry.fields.get("scenes"), &scene_map);
        let label = relation_kind
            .clone()
            .or_else(|| entry_name.clone())
            .unwrap_or_else(|| entry.id.clone());
        let bidirectional = from_view.is_some() && to_view.is_some();

        if let Some(&i) = node_idx.get(&from)
            && let Some(n) = nodes.get_mut(i)
        {
            n.relation_count += 1;
        }
        if to != from
            && let Some(&i) = node_idx.get(&to)
            && let Some(n) = nodes.get_mut(i)
        {
            n.relation_count += 1;
        }

        edges.push(RelationEdge {
            id: format!("rel:{}", entry.path),
            kind: RelationEdgeKind::Relationship,
            from,
            to,
            label,
            bidirectional,
            entry_id: Some(entry.id.clone()),
            entry_path: Some(entry.path.clone()),
            entry_name,
            relation_kind,
            from_view,
            to_view,
            start,
            change,
            secret,
            field_key: None,
            weight: None,
            scenes,
        });
    }

    // 3. キャラクター間の `ref<character>` / `list<ref<character>>` 参照エッジ（点線）。
    if let Some(char_def) = project.bible.types.iter().find(|t| t.id == char_type) {
        let mut seen_refs: BTreeSet<(String, String, String)> = BTreeSet::new();
        for entry in &project.bible.entries {
            if !accepted_char_paths.contains(entry.path.as_str()) {
                continue;
            }
            let entry_label = non_empty_field(entry, "name").unwrap_or_else(|| entry.id.clone());
            for field in &char_def.fields {
                if field.kind.ref_target() != Some(char_type.as_str()) {
                    continue;
                }
                let Some(val) = entry.fields.get(&field.key) else {
                    continue;
                };
                let label = if field.label.trim().is_empty() {
                    field.key.clone()
                } else {
                    field.label.clone()
                };
                for target in extract_ref_ids(&field.kind, val) {
                    if !node_idx.contains_key(&target) {
                        warnings.push(RelationWarning {
                            entry_id: entry.id.clone(),
                            entry_path: entry.path.clone(),
                            message: format!(
                                "{entry_label} の{label}に未登録の人物（{target}）が指定されています"
                            ),
                        });
                        continue;
                    }
                    if target == entry.id {
                        continue;
                    }
                    if !seen_refs.insert((entry.id.clone(), target.clone(), field.key.clone())) {
                        continue;
                    }
                    edges.push(RelationEdge {
                        id: format!("ref:{}:{}:{}", entry.id, field.key, target),
                        kind: RelationEdgeKind::Reference,
                        from: entry.id.clone(),
                        to: target,
                        label: label.clone(),
                        bidirectional: false,
                        entry_id: Some(entry.id.clone()),
                        entry_path: Some(entry.path.clone()),
                        entry_name: Some(entry_label.clone()),
                        relation_kind: None,
                        from_view: None,
                        to_view: None,
                        start: None,
                        change: None,
                        secret: None,
                        field_key: Some(field.key.clone()),
                        weight: None,
                        scenes: Vec::new(),
                    });
                }
            }
        }
    }

    // 4. 同一シーン共演エッジ（点線・トグル表示。上限件数で共演数の多い組を優先）。
    let mut co_pairs: Vec<((String, String), usize, Vec<RelationSceneRef>)> = pair_scenes
        .into_iter()
        .map(|(pair, (weight, scenes))| (pair, weight, scenes))
        .collect();
    let co_appearance_truncated = co_pairs.len() > MAX_CO_APPEARANCE_EDGES;
    if co_appearance_truncated {
        co_pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        co_pairs.truncate(MAX_CO_APPEARANCE_EDGES);
    }
    for ((a, b), weight, scenes) in co_pairs {
        edges.push(RelationEdge {
            id: format!("co:{a}:{b}"),
            kind: RelationEdgeKind::CoAppearance,
            from: a,
            to: b,
            label: format!("{weight}シーン共演"),
            bidirectional: true,
            entry_id: None,
            entry_path: None,
            entry_name: None,
            relation_kind: None,
            from_view: None,
            to_view: None,
            start: None,
            change: None,
            secret: None,
            field_key: None,
            weight: Some(weight),
            scenes,
        });
    }

    RelationGraph {
        character_type_id: char_type,
        relationship_type_id,
        relationship_kinds,
        existing_relationship_ids,
        nodes,
        edges,
        co_appearance_truncated,
        warnings,
    }
}

fn extract_scene_refs(
    value: Option<&serde_json::Value>,
    scene_map: &BTreeMap<&str, RelationSceneRef>,
) -> Vec<RelationSceneRef> {
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();
    match value {
        Some(serde_json::Value::Array(items)) => {
            for item in items {
                if let Some(s) = scalar_text(item)
                    && !s.is_empty()
                    && seen.insert(s.clone())
                {
                    ids.push(s);
                }
            }
        }
        Some(other) => {
            if let Some(s) = scalar_text(other)
                && !s.is_empty()
                && seen.insert(s.clone())
            {
                ids.push(s);
            }
        }
        None => {}
    }
    ids.into_iter()
        .map(|id| {
            scene_map
                .get(id.as_str())
                .cloned()
                .unwrap_or(RelationSceneRef {
                    title: id.clone(),
                    id,
                    file: String::new(),
                    route: None,
                    exists: false,
                })
        })
        .collect()
}
