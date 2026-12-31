//! フロー図からの編集（T2-9、D060）：辺を引いたときに、本文にジャンプか選択肢を書き足す内容を作る。スタブの
//! シーンを足すのは `ideas::stub_scene` と同じ（`workspace::Workspace::add_stub`）。プロット表示（T4-34、D092）の
//! 挿入位置からは、前のカードの直後か先頭のカードの直前にも足す（[`StubPlace`]、[`stub_text`]）。カードの題名と要約を
//! 直すのは、見出しの題名（[`set_heading_title`]）と `summary` の行（`ai::set_meta_line`・[`remove_meta_line`]）だけ。
//!
//! - どれも書き足しだけで、人が書いた行は1バイトも変えない（設計の原則6の考え）。
//! - ジャンプ：シーンの最後の内容の行（空行とコメントの行を除く）の後ろに `-> 行き先` を足す。シーンに行き先の
//!   決まった文（ジャンプ、`@エンディング`、`@戻る`、どの枝もそうなる選択肢と条件分岐。`check` の流れと同じ）が
//!   あれば、その後ろは実行されないので拒否する（選択肢として足させる）。最後の文が閉じていないブロック（E103）でも、
//!   中に入ってしまうので拒否する。
//! - 選択肢：シーンの最後が選択ブロックなら、その `@end` の前に `- 表示文 -> 行き先` を足す（字下げは最初の選択肢
//!   にそろえる）。そうでなければ、最後の内容の行の後ろに `@選択`・選択肢・`@end` のブロックを足す（シーンが行き先
//!   の決まった終わり方なら拒否する）。
//! - 改行は、そのファイルの改行にそろえる。

use serde::{Deserialize, Serialize};

use crate::ast::{DirectiveKind, Scene, Stmt};
use crate::project::Project;
use crate::syntax::parse;

/// フロー図で引いた辺。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FlowEdge {
    /// ジャンプを足す。
    Jump { from: String, to: String },
    /// 選択肢を足す。
    Choice {
        from: String,
        to: String,
        label: String,
    },
}

/// 書き足した結果：ファイルと、書き足した後の内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowInsert {
    pub file: String,
    pub text: String,
    /// 書き足した範囲（バイト位置）。
    pub inserted: (usize, usize),
}

/// 文の後ろへは進めない（行き先が決まっている）か。枝の中のどこかに行き先の決まった文があれば、その枝は出ていく
/// （仕様書13節。`check` の `terminates` と同じ）。
fn terminal(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Jump(_) => true,
        Stmt::Directive(d) => {
            matches!(d.kind, DirectiveKind::Ending { .. } | DirectiveKind::Return)
        }
        Stmt::Choice(c) => {
            !c.options.is_empty()
                && c.options
                    .iter()
                    .all(|o| o.jump.is_some() || o.body.iter().any(terminal))
        }
        Stmt::If(block) => {
            block
                .else_branch
                .as_ref()
                .is_some_and(|e| e.body.iter().any(terminal))
                && block.branches.iter().all(|b| b.body.iter().any(terminal))
        }
        _ => false,
    }
}

/// 閉じていないブロック（E103）か。
fn unclosed(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Choice(c) => c.end.is_none(),
        Stmt::If(b) => b.end.is_none(),
        Stmt::Raw(r) => r.end.is_none(),
        _ => false,
    }
}

fn newline_of(text: &str) -> &'static str {
    match text.find('\n') {
        Some(at) if at > 0 && text.as_bytes().get(at - 1) == Some(&b'\r') => "\r\n",
        _ => "\n",
    }
}

/// シーンの最後の内容の行（空行を除く）の終わり（改行の後ろ）。`end` は次のシーンの見出しの始まり（無ければ
/// ファイルの終わり）。
fn after_last_line(text: &str, scene: &Scene, end: usize) -> usize {
    let region = text.get(scene.span.start..end).unwrap_or_default();
    let mut at = scene.span.start;
    let mut last = scene.span.end;
    for line in region.split_inclusive('\n') {
        let next = at + line.len();
        let body = line.trim_matches([' ', '\t', '\r', '\n']);
        if !body.is_empty() && !body.starts_with("//") {
            last = next;
        }
        at = next;
    }
    last
}

/// 選択肢の表示文を確認する：1行で、`->` と ` if ` を含まない（選択肢の行の書き方と取り違えないため。仕様書
/// 11節）。
fn check_label(label: &str) -> Result<&str, String> {
    // 前後の半角空白とタブだけを除く（全角空白は本文の一部）。
    let label = label.trim_matches([' ', '\t']);
    if label.is_empty() || label.contains(['\n', '\r']) {
        return Err("選択肢の表示文を1行で書いてください".to_owned());
    }
    // `- if x` は条件として読まれる（` if ` の前の空白は、`-` の後の空白と兼ねる。仕様書11節）。
    if label.contains("->")
        || label.contains(" if ")
        || label.contains("\tif ")
        || label.starts_with("if ")
        || label.starts_with("if\t")
    {
        return Err(
            "選択肢の表示文には「->」と「if 」を書けません（条件と飛び先の書き方と取り違えるため）"
                .to_owned(),
        );
    }
    Ok(label)
}

/// 辺を引いたときに書き足す内容を作る。
pub fn insert_edge(project: &Project, edge: &FlowEdge) -> Result<FlowInsert, String> {
    insert_edge_with(project, edge, &[])
}

/// 選択肢を足す内容を作る。`effects` は選んだときの `@設定` の行（選択肢の中に字下げして、行き先の前に書く。
/// 提案ノードの採用。T3-10）。
pub fn insert_choice(
    project: &Project,
    from: &str,
    to: &str,
    label: &str,
    effects: &[String],
) -> Result<FlowInsert, String> {
    for effect in effects {
        let t = effect.trim();
        if !(t.starts_with("@設定 ") || t.starts_with("@set ")) || t.contains(['\n', '\r']) {
            return Err(format!("選択肢の中に書けるのは @設定 の行だけです：{t}"));
        }
    }
    insert_edge_with(
        project,
        &FlowEdge::Choice {
            from: from.to_owned(),
            to: to.to_owned(),
            label: label.to_owned(),
        },
        effects,
    )
}

/// 選択肢の行（と内容）。
fn option_lines(indent: &str, label: &str, to: &str, effects: &[String], nl: &str) -> String {
    if effects.is_empty() {
        return format!("{indent}- {label} -> {to}{nl}");
    }
    let mut out = format!("{indent}- {label}{nl}");
    for effect in effects {
        out.push_str(&format!("{indent}  {}{nl}", effect.trim()));
    }
    out.push_str(&format!("{indent}  -> {to}{nl}"));
    out
}

fn insert_edge_with(
    project: &Project,
    edge: &FlowEdge,
    effects: &[String],
) -> Result<FlowInsert, String> {
    let (from, to) = match edge {
        FlowEdge::Jump { from, to } | FlowEdge::Choice { from, to, .. } => (from, to),
    };
    let options = project.parse_options();
    let mut found = None;
    let mut target = false;
    for file in &project.files {
        let parsed = parse(&file.text, &options);
        let scenes = &parsed.chapter.scenes;
        for (i, scene) in scenes.iter().enumerate() {
            let id = scene.id.as_ref().map(|s| s.value.as_str());
            if id == Some(to.as_str()) {
                target = true;
            }
            if id == Some(from.as_str()) && found.is_none() {
                let end = scenes
                    .get(i + 1)
                    .map_or(file.text.len(), |next| next.span.start);
                found = Some((file, scene.clone(), end));
            }
        }
    }
    let Some((file, scene, end)) = found else {
        return Err(format!("シーン {from} がありません"));
    };
    if !target {
        return Err(format!("シーン {to} がありません"));
    }
    let text = &file.text;
    let nl = newline_of(text);
    let last = scene.body.last();
    if last.is_some_and(unclosed) {
        return Err(format!(
            "シーン {from} の最後のブロックが @end で閉じていません（E103）。閉じてから足してください"
        ));
    }
    let ends = scene.body.iter().any(terminal);
    let insert_at = |at: usize, add: &str| -> (String, (usize, usize)) {
        let head = text.get(..at).unwrap_or_default();
        let tail = text.get(at..).unwrap_or_default();
        let lead = if head.is_empty() || head.ends_with('\n') {
            ""
        } else {
            nl
        };
        let start = head.len() + lead.len();
        (
            format!("{head}{lead}{add}{tail}"),
            (start, start + add.len()),
        )
    };
    let (new_text, inserted) = match edge {
        FlowEdge::Jump { .. } => {
            if ends {
                return Err(format!(
                    "シーン {from} は行き先の決まった終わり方（ジャンプ、エンディングなど）なので、ジャンプを足しても届きません。選択肢として足してください"
                ));
            }
            insert_at(after_last_line(text, &scene, end), &format!("-> {to}{nl}"))
        }
        FlowEdge::Choice { label, .. } => {
            let label = check_label(label)?;
            match last {
                Some(Stmt::Choice(choice)) if choice.end.is_some() => {
                    // そのブロックより前に行き先の決まった文があれば、ブロックに届かない。
                    let before = scene.body.len().saturating_sub(1);
                    if scene.body.iter().take(before).any(terminal) {
                        return Err(format!(
                            "シーン {from} の最後の選択ブロックは、その前のジャンプなどで届きません"
                        ));
                    }
                    let end_line = choice.end.map_or(0, |s| s.start);
                    // 字下げは最初の選択肢の行にそろえる。
                    let indent = choice
                        .options
                        .first()
                        .and_then(|o| {
                            let line_start = text
                                .get(..o.span.start)
                                .and_then(|h| h.rfind('\n'))
                                .map_or(0, |n| n + 1);
                            let line = text.get(line_start..)?;
                            let body = line.trim_start_matches([' ', '\t']);
                            line.get(..line.len() - body.len())
                        })
                        .unwrap_or_default();
                    // `@end` の行の始まり（字下げを含む）。
                    let at = text
                        .get(..end_line)
                        .and_then(|h| h.rfind('\n'))
                        .map_or(0, |n| n + 1);
                    insert_at(at, &option_lines(indent, label, to, effects, nl))
                }
                _ => {
                    if ends {
                        return Err(format!(
                            "シーン {from} は行き先の決まった終わり方（ジャンプ、エンディングなど）なので、選択肢を足しても届きません"
                        ));
                    }
                    insert_at(
                        after_last_line(text, &scene, end),
                        &format!(
                            "@選択{nl}{}@end{nl}",
                            option_lines("", label, to, effects, nl)
                        ),
                    )
                }
            }
        }
    };
    Ok(FlowInsert {
        file: file.path.clone(),
        text: new_text,
        inserted,
    })
}

/// スタブのシーンを書く位置（プロット表示の挿入位置。T4-34）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StubPlace {
    /// 章の末尾（フロー図の「＋ スタブを足す」と、空のセルの挿入位置）。
    #[default]
    End,
    /// このシーンの見出しの直前（セルの先頭の挿入位置）。
    Before { scene: String },
    /// このシーンのブロック（見出しから次の見出しの手前まで）の直後（カードの後ろの挿入位置）。
    After { scene: String },
}

/// 章の `at`（行の始まりのバイト位置。次のシーンの見出しの始まりか、章の終わり）に書き込むスタブのシーン：見出し
/// と、要約とルートがあればメタ情報。前の行とは空行で分け（もう空行で終わっていれば足さない）、後ろに見出しが
/// 続くなら空行で分ける。改行は章の改行にそろえる。
pub fn stub_text(
    text: &str,
    at: usize,
    title: &str,
    id: &str,
    summary: Option<&str>,
    route: Option<&str>,
    status: Option<&str>,
) -> String {
    let nl = chapter_newline(text);
    let mut block = format!("## {title} #{id}{nl}");
    if summary.is_some() || route.is_some() || status.is_some() {
        block.push_str(&format!("---{nl}"));
        if let Some(summary) = summary {
            block.push_str(&format!("summary: {summary}{nl}"));
        }
        if let Some(route) = route {
            block.push_str(&format!("route: {route}{nl}"));
        }
        if let Some(status) = status {
            block.push_str(&format!("status: {status}{nl}"));
        }
        block.push_str(&format!("---{nl}"));
    }
    placed_block(text, at, &block)
}

/// 足すスタブのメタ情報（要約・ルート・AI の案から足すか。T4-38）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StubMeta<'a> {
    pub summary: Option<&'a str>,
    pub route: Option<&'a str>,
    /// AI のカード案から足す（`status: ai-draft` を書く）。
    pub ai_draft: bool,
}

/// 章の改行（`\r\n` があればそれ）。
pub fn chapter_newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// 章の `at`（行の始まり。次のシーンの見出しの始まりか、章の終わり）にシーンのブロック（改行で終わる）を置くときに
/// 書き込む内容：前の行とは空行で分け（もう空行で終わっていれば足さない）、後ろに見出しが続くなら空行で分ける。
pub fn placed_block(text: &str, at: usize, block: &str) -> String {
    let nl = chapter_newline(text);
    let head = text.get(..at).unwrap_or(text);
    let mut out = String::new();
    if !head.is_empty() && !head.ends_with('\n') {
        out.push_str(nl);
    }
    // 前が無いか、もう空行で終わっていれば、空行を足さない。
    let blank_end =
        head.trim_end_matches(['\r', '\n']).is_empty() || head.ends_with(&format!("{nl}{nl}"));
    if !blank_end {
        out.push_str(nl);
    }
    out.push_str(block);
    if at < text.len() {
        out.push_str(nl);
    }
    out
}

/// 動かすシーンのブロック（見出しから次の見出しの手前まで）：後ろの空行を除いて改行1つで終え、改行を `nl` にそろえる
/// （プロット表示で動かす。T4-35）。
pub fn moved_block(block: &str, nl: &str) -> String {
    let body = block.trim_end_matches(['\r', '\n']);
    let mut out = String::new();
    for line in body.split('\n') {
        out.push_str(line.strip_suffix('\r').unwrap_or(line));
        out.push_str(nl);
    }
    out
}

/// 章から `start..end`（シーンのブロック）を抜いた内容。ブロックが章の終わりにあれば、前の区切りの空行も除く（改行1つで
/// 終える）。
pub fn without_block(text: &str, start: usize, end: usize) -> String {
    let head = text.get(..start).unwrap_or_default();
    let tail = text.get(end..).unwrap_or_default();
    if !tail.is_empty() {
        return format!("{head}{tail}");
    }
    let trimmed = head.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return String::new();
    }
    format!("{trimmed}{}", chapter_newline(text))
}

/// メタ情報の1行の値を確認する：前後の半角空白とタブを除き（全角空白は値の一部として残す）、空でなく、改行を
/// 含まず、リスト（`[…]`）や `---` と読み違えないもの。
pub fn meta_value(value: &str) -> Result<String, String> {
    let value = value.trim_matches([' ', '\t']);
    if value.trim_matches('\u{3000}').is_empty() {
        return Err("値が空です".to_owned());
    }
    if value.contains(['\n', '\r']) {
        return Err("値は1行で書きます（改行を含められません）".to_owned());
    }
    if (value.starts_with('[') && value.ends_with(']')) || value == "---" {
        return Err(format!(
            "「{value}」はメタ情報のリストか区切りと読み違えるので、書きません"
        ));
    }
    Ok(value.to_owned())
}

/// シーンの本文（見出しから）の、見出しの題名（`##` の後ろの空白の後から、最後の ` #` の手前まで。` #` が無ければ
/// 行の終わりの空白の手前まで。仕様書5節）を `title` にする。シーンIDとほかの行は1バイトも変えない。題名が空の
/// 見出し（`## #s01`）は `## 題名 #s01` にする。
pub fn set_heading_title(scene_text: &str, title: &str) -> Result<String, String> {
    let line_end = scene_text.find('\n').unwrap_or(scene_text.len());
    let line = scene_text.get(..line_end).unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line);
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let not_heading = || "シーンの見出しの行ではありません".to_owned();
    // `##` の後ろ（空白から。仕様書の読み方と同じく、ここから最後の ` #` を探す）。
    let after = line
        .get(indent..)
        .and_then(|l| l.strip_prefix("##"))
        .filter(|a| a.starts_with(' '))
        .ok_or_else(not_heading)?;
    let base = indent + 2;
    let lead = after.len() - after.trim_start_matches([' ', '\t']).len();
    let (start, end, title) = match after.rfind(" #") {
        // 題名が空（` #` が `##` の直後の空白から始まる）：`## ` の後ろに題名と空白を入れる。
        Some(at) if at < lead => (base + at, base + at, format!(" {title}")),
        Some(at) => (base + lead, base + at, title.to_owned()),
        None => (
            base + lead,
            line.trim_end_matches([' ', '\t']).len().max(base + lead),
            title.to_owned(),
        ),
    };
    let head = scene_text.get(..start).ok_or_else(not_heading)?;
    let tail = scene_text.get(end..).ok_or_else(not_heading)?;
    Ok(format!("{head}{title}{tail}"))
}

/// シーンの本文（見出しから）のメタ情報から、`key` の行をすべて消す。メタ情報の中が空行だけになれば、`---` の
/// 行も消す。メタ情報が無ければそのまま。閉じていない（E102）なら、その理由。
pub fn remove_meta_line(scene_text: &str, key: &str) -> Result<String, String> {
    let lines: Vec<&str> = scene_text.split_inclusive('\n').collect();
    let is_fence = |l: &str| l.trim_end_matches(['\r', '\n']).trim() == "---";
    if !lines.get(1).is_some_and(|l| is_fence(l)) {
        return Ok(scene_text.to_owned());
    }
    let Some(close) = lines
        .iter()
        .enumerate()
        .skip(2)
        .find(|(_, l)| is_fence(l))
        .map(|(i, _)| i)
    else {
        return Err("メタ情報が閉じていない（E102）ので、書きません".to_owned());
    };
    let inner: Vec<&str> = lines
        .get(2..close)
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|l| l.split(':').next().is_none_or(|k| k.trim() != key))
        .collect();
    let mut out = String::from(lines.first().copied().unwrap_or_default());
    if inner.iter().any(|l| !l.trim().is_empty()) {
        out.push_str(lines.get(1).copied().unwrap_or_default());
        out.extend(inner);
        out.push_str(lines.get(close).copied().unwrap_or_default());
    }
    for line in lines.get(close + 1..).unwrap_or_default() {
        out.push_str(line);
    }
    Ok(out)
}
