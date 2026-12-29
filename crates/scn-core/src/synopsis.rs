//! あらすじ（`plot/*.md`。T4-36、D092。`docs/spec/project-files.md` の16節）：ルートごとの散文の筋。スタブより上の
//! 下書きの層で、本文の流れには関わらない。フロントマターの `route` でプロット表示の列と結ぶ（無ければ `route` の
//! 無いシーンの列）。ここは読み方と、新しく作るときの名前と中身だけ。書くのは `workspace`。

use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::bible::{body_of, front_fields, yaml_scalar};

/// あらすじのフォルダ。
pub const PLOT_DIR: &str = "plot";

/// 1つのあらすじ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Synopsis {
    pub file: String,
    /// 結ぶルート（メタ情報の `route` の値。`None` は `route` の無いシーンの列）。
    pub route: Option<String>,
    /// フロントマターの後ろの本文。
    pub body: String,
    /// ファイルの中身（書くときに、読んだときの中身と比べる）。
    pub text: String,
}

/// 作品のあらすじと、読み飛ばしたもの（知らせる文）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Synopses {
    pub synopses: Vec<Synopsis>,
    pub problems: Vec<String>,
}

impl Synopses {
    /// そのルートのあらすじ。
    pub fn for_route(&self, route: Option<&str>) -> Option<&Synopsis> {
        self.synopses.iter().find(|s| s.route.as_deref() == route)
    }
}

/// あらすじのパス（`plot/<名前>.md`）か。
pub fn is_plot_path(file: &str) -> bool {
    match file.split('/').collect::<Vec<_>>().as_slice() {
        [PLOT_DIR, name] => name.ends_with(".md") && !name.starts_with('.') && !name.contains('\\'),
        _ => false,
    }
}

/// 1つのあらすじを読む。読めなければ、そのわけ。
fn read_synopsis(file: &str, text: &str) -> Result<Synopsis, String> {
    let fields =
        front_fields(text).map_err(|e| format!("フロントマターをYAMLとして読めません（{e}）"))?;
    let route = match fields.get("route") {
        None | Some(Value::Null) => None,
        // 前後の半角空白とタブだけを除く（全角空白は値の一部。メタ情報の値と同じ）。
        Some(Value::String(s)) if !s.trim_matches([' ', '\t']).is_empty() => {
            Some(s.trim_matches([' ', '\t']).to_owned())
        }
        Some(_) => return Err("route は文字列で書きます".to_owned()),
    };
    Ok(Synopsis {
        file: file.to_owned(),
        route,
        body: body_of(text).to_owned(),
        text: text.to_owned(),
    })
}

/// 作品のあらすじ（`plot/` の直下の `*.md` をファイル名の順に）。同じ `route` が2つ以上あれば先のものを使う。
pub fn read_synopses(root: &Path) -> Synopses {
    let mut out = Synopses::default();
    let dir = root.join(PLOT_DIR);
    if crate::project::ensure_inside_root(root, &dir).is_err() {
        return out;
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return out;
    };
    let mut files: Vec<(String, Option<String>)> = entries
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_file())
                && crate::project::ensure_inside_root(root, &e.path()).is_ok()
        })
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.ends_with(".md") && !name.starts_with('.')).then(|| {
                let text = fs::read(e.path())
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok());
                (format!("{PLOT_DIR}/{name}"), text)
            })
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (file, text) in files {
        let Some(text) = text else {
            out.problems
                .push(format!("{file} はUTF-8で読めないので、読み飛ばしました"));
            continue;
        };
        // 中身はそのまま持つ（先頭の BOM も。書くときにディスクの中身と比べるため。フロントマターと本文の読み方は
        // BOM を読み飛ばす）。
        match read_synopsis(&file, &text) {
            Ok(synopsis) => {
                if let Some(first) = out.for_route(synopsis.route.as_deref()) {
                    out.problems.push(format!(
                        "{file} は {} と同じルート（{}）のあらすじなので、読み飛ばしました",
                        first.file,
                        synopsis.route.as_deref().unwrap_or("ルートの無い列")
                    ));
                } else {
                    out.synopses.push(synopsis);
                }
            }
            Err(e) => out.problems.push(format!("{file}：{e}。読み飛ばしました")),
        }
    }
    out
}

/// ルートの名前をそのままファイル名にできるか（使えない字・制御文字を含まない、`.` で始まらない、空でない）。
fn file_name_of(route: &str) -> Option<String> {
    let name = route.trim();
    let bad = |c: char| {
        matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
    };
    (!name.is_empty() && !name.starts_with('.') && !name.chars().any(bad))
        .then(|| format!("{PLOT_DIR}/{name}.md"))
}

/// 新しいあらすじのファイル名：ルートの名前をそのまま使えて、まだ無ければ `plot/<ルート>.md`、ほかは
/// `plot/route-NNN.md`（使われていない最初の番号。R238）。
pub fn new_synopsis_file(root: &Path, route: Option<&str>) -> String {
    if let Some(file) = route.and_then(file_name_of)
        && !root.join(&file).exists()
    {
        return file;
    }
    let mut n = 1_u32;
    loop {
        let file = format!("{PLOT_DIR}/route-{n:03}.md");
        if !root.join(&file).exists() {
            return file;
        }
        n += 1;
    }
}

/// 新しいあらすじの中身：`route` があればフロントマターに書き、本文（終わりに改行）を続ける。
pub fn new_synopsis_text(route: Option<&str>, body: &str) -> String {
    let body = body.trim_end_matches(['\n', '\r']);
    let body = if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    };
    match route {
        Some(route) => format!("---\nroute: {}\n---\n{body}", yaml_scalar(route)),
        // 本文が `---` で始まるなら、フロントマターと読み違えないように空のフロントマターを置く。
        None if body.starts_with("---") => format!("---\n---\n{body}"),
        None => body,
    }
}
