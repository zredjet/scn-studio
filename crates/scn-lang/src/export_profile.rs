//! 出力プロファイル（`export/renpy.yaml` 等）の共通データ構造と軽量 YAML パーサ。
//!
//! `rename`（言語コア側）と各エクスポータ（`renpy`/`tyrano`/`utage`/`book`/`plugin`）の双方が
//! エクスポータ本体へ依存せずにプロファイル定義を読めるように分離している（T8-12 / D107）。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};

use serde::Serialize;
use yaml_serde::Value as Yaml;

use crate::project::without_bom;

/// 出力プロファイルの置き場所（作品フォルダから）。
pub const RENPY_PROFILE: &str = "export/renpy.yaml";

/// 書き出し先の既定（作品フォルダから）。
pub const DEFAULT_OUTPUT: &str = "export/renpy";

/// 出力プロファイル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenpyProfile {
    /// 書き出し先（作品フォルダから）。
    pub output: String,
    /// 背景の画像の名前（`{file_stem}` を置き換える）。
    pub background_image: String,
    /// 立ち絵の画像の名前（`{char_id}`・`{expr_stem}` を置き換える）。
    pub sprite_image: String,
    /// 位置（IR の値 `left`・`center`・`right`）から Ren'Py の位置へ。
    pub positions: BTreeMap<String, String>,
    /// トランジションの名前から Ren'Py のトランジションへ（`None` は付けない）。
    pub transitions: BTreeMap<String, String>,
    /// `@効果` の名前から Ren'Py の文へ（例：`with vpunch`）。
    pub fx: BTreeMap<String, String>,
    /// ボイスのファイル名（`{char_id}`・`{line_id}`。作品フォルダの `assets/` から数える）。
    pub voice: Option<String>,
    /// エンディングで書く文。
    pub ending: String,
    /// 変数名（`akari.好感度`）から Ren'Py の名前へ（書かなければ自動で作る）。
    pub variables: BTreeMap<String, String>,
    /// キャラクター ID から Ren'Py の名前へ（書かなければ自動で作る）。
    pub characters: BTreeMap<String, String>,
    /// 台詞のフォント（作品フォルダからの相対パスか、絶対パス）。日本語を見せるのに要る。
    pub font: Option<String>,
    /// `label start` を書くか。
    pub start_label: bool,
}

impl Default for RenpyProfile {
    fn default() -> Self {
        let pairs = |items: &[(&str, &str)]| {
            items
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect::<BTreeMap<_, _>>()
        };
        Self {
            output: DEFAULT_OUTPUT.to_owned(),
            background_image: "bg {file_stem}".to_owned(),
            sprite_image: "{char_id} {expr_stem}".to_owned(),
            positions: pairs(&[("left", "left"), ("center", "center"), ("right", "right")]),
            transitions: pairs(&[("フェード", "fade"), ("即時", "None")]),
            fx: BTreeMap::new(),
            voice: None,
            ending: "$ renpy.full_restart()".to_owned(),
            variables: BTreeMap::new(),
            characters: BTreeMap::new(),
            font: None,
            start_label: true,
        }
    }
}

pub fn yaml_text(value: &Yaml) -> Option<String> {
    match value {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Number(n) => Some(n.to_string()),
        Yaml::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// 文字列から文字列への対応表を読む。値の `null` は `None`（トランジションを付けない）。
pub fn yaml_map(root: &Yaml, key: &str, problems: &mut Vec<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    match root.get(key) {
        None | Some(Yaml::Null) => {}
        Some(Yaml::Mapping(map)) => {
            for (k, v) in map {
                let Some(k) = yaml_text(k) else {
                    problems.push(format!("{key} のキーは文字列で書きます"));
                    continue;
                };
                match v {
                    Yaml::Null => {
                        out.insert(k, "None".to_owned());
                    }
                    v => match yaml_text(v) {
                        Some(v) => {
                            out.insert(k, v);
                        }
                        None => problems.push(format!("{key} の {k} の値は文字列で書きます")),
                    },
                }
            }
        }
        Some(_) => problems.push(format!("{key} は対応表で書きます")),
    }
    out
}

pub fn yaml_string(root: &Yaml, key: &str, problems: &mut Vec<String>) -> Option<String> {
    match root.get(key) {
        None | Some(Yaml::Null) => None,
        Some(value) => {
            let text = yaml_text(value);
            if text.is_none() {
                problems.push(format!("{key} は文字列で書きます"));
            }
            text
        }
    }
}

/// 位置のキーワードを、IR の値（英語）にそろえる。
pub fn position_key(key: &str) -> &str {
    match key {
        "左" => "left",
        "中" => "center",
        "右" => "right",
        _ => key,
    }
}

/// 作品フォルダの中を指す相対パスか（`..` や絶対パスでない）。
pub fn relative_inside(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// 出力プロファイルを読む。無ければ既定。値の誤りは読み飛ばして既定を使い、何を読み飛ばしたかを返す
/// （書き出しは止めない。D053）。知らないキー（`command` など、後のフェーズで使うものを含む）は、作品フォルダの
/// ほかのファイルと同じく、通知なしに読み飛ばす（`docs/spec/project-files.md`）。
pub fn read_profile(root: &Path) -> (RenpyProfile, Vec<String>) {
    let mut profile = RenpyProfile::default();
    let mut problems = Vec::new();
    let text = match fs::read_to_string(root.join(RENPY_PROFILE)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (profile, problems),
        Err(e) => {
            problems.push(format!("読めません：{e}。既定の設定で書き出します"));
            return (profile, problems);
        }
    };
    let yaml: Yaml = match yaml_serde::from_str(without_bom(&text)) {
        Ok(value) => value,
        Err(e) => {
            problems.push(format!(
                "YAMLとして読めません：{e}。既定の設定で書き出します"
            ));
            return (profile, problems);
        }
    };
    if !yaml.is_mapping() {
        if !yaml.is_null() {
            problems.push("対応表で書きます。既定の設定で書き出します".to_owned());
        }
        return (profile, problems);
    }
    match yaml_string(&yaml, "target", &mut problems) {
        Some(target) if target != "renpy" => {
            problems.push(format!("target が renpy ではありません（{target}）"));
        }
        _ => {}
    }
    if let Some(output) = yaml_string(&yaml, "output", &mut problems) {
        if relative_inside(&output) {
            profile.output = output;
        } else {
            problems.push(format!(
                "output は作品フォルダの中を指す相対パスで書きます（{output}）。{DEFAULT_OUTPUT} に書き出します"
            ));
        }
    }
    for (key, value) in yaml_map(&yaml, "images", &mut problems) {
        match key.as_str() {
            "背景" | "background" => profile.background_image = value,
            "立ち絵" | "sprite" => profile.sprite_image = value,
            _ => {}
        }
    }
    for (key, value) in yaml_map(&yaml, "positions", &mut problems) {
        let key = position_key(&key);
        if matches!(key, "left" | "center" | "right") {
            profile.positions.insert(key.to_owned(), value);
        }
    }
    profile
        .transitions
        .extend(yaml_map(&yaml, "transitions", &mut problems));
    profile.fx = yaml_map(&yaml, "fx", &mut problems);
    profile.variables = yaml_map(&yaml, "variables", &mut problems);
    profile.characters = yaml_map(&yaml, "characters", &mut problems);
    match yaml.get("voice") {
        None | Some(Yaml::Null) => {}
        Some(voice) => match voice.get("pattern").and_then(yaml_text) {
            Some(pattern) => profile.voice = Some(pattern),
            None => problems.push("voice は { pattern: \"…\" } で書きます".to_owned()),
        },
    }
    if let Some(ending) = yaml_string(&yaml, "ending", &mut problems) {
        profile.ending = ending;
    }
    profile.font = yaml_string(&yaml, "font", &mut problems);
    match yaml.get("start_label") {
        None | Some(Yaml::Null) => {}
        Some(Yaml::Bool(b)) => profile.start_label = *b,
        Some(_) => problems.push("start_label は true か false で書きます".to_owned()),
    }
    (profile, problems)
}
