//! 補完の候補（言語サーバー。T3-15）：カーソルより前の行の文字から文脈を決め、候補を作る。決まりはアプリの
//! エディタの補完（`app/src/editor/complete.ts`。T1-8、D047）と同じ：
//!
//! - シーン見出しの ` #` の後ろ → 空いているシーンID
//! - `->` の後ろ → シーンID
//! - 文中の `{se ` の後ろ → 効果音
//! - 行頭の `@`（全角の `＠` も）→ 命令。命令の後ろ → 引数（背景名、キャラ、差分、位置、曲名、効果音、シーンID、
//!   変数）
//! - 行頭のキャラ名 → `名前「」`（カーソルは括弧の中）

use std::collections::BTreeSet;

use serde::Serialize;

use crate::Span;
use crate::ir::Ir;
use crate::project::Project;
use crate::syntax::{BGM_STOP, DIRECTIVES, POSITIONS};

/// 補完の候補の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionKind {
    Scene,
    Character,
    Variable,
    Asset,
    Directive,
    Keyword,
}

/// 補完候補を選んだときの動作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompletionAction {
    /// 通常の文字挿入（`insert` と `cursor` を使う）。
    Insert,
    /// 存在しないシーンIDへのジャンプ後に、章の末尾へスタブを足す（アプリのエディタ専用）。
    CreateStub { scene_id: String },
}

/// 補完の動作オプション。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CompleteOptions {
    /// `->` の後ろに実在しないシーンIDを打ったとき、章の末尾へスタブを作る候補を出すか（アプリのみ `true`）。
    pub allow_create_stub: bool,
}

/// 補完の候補。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Completion {
    pub label: String,
    pub detail: String,
    pub kind: CompletionKind,
    /// 置き換える範囲（今打っている語。本文のバイト位置）。
    pub span: Span,
    /// 入れる文字。`cursor` は入れた後のカーソルの位置（入れる文字の頭からのバイト数。無ければ末尾）。
    pub insert: String,
    pub cursor: Option<usize>,
    /// 選んだときの追加動作。
    pub action: CompletionAction,
}

/// 文字列内の UTF-8 バイト位置を UTF-16 コード単位位置へ変換する（境界外は末尾に丸める）。
pub fn utf8_to_utf16(text: &str, byte: usize) -> usize {
    let clamped = byte.min(text.len());
    let mut end = clamped;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).map_or(0, |s| s.encode_utf16().count())
}

/// 文字列内の UTF-16 コード単位位置を UTF-8 バイト位置へ変換する（サロゲートペア途中は文字先頭に丸め、境界外は末尾）。
pub fn utf16_to_utf8(text: &str, utf16: usize) -> usize {
    let mut units = 0usize;
    for (byte, ch) in text.char_indices() {
        let next = units + ch.len_utf16();
        if next > utf16 {
            return byte;
        }
        units = next;
    }
    text.len()
}

/// 前方一致（英字の大文字と小文字は区別しない）。
fn matches(candidate: &str, typed: &str) -> bool {
    candidate.to_lowercase().starts_with(&typed.to_lowercase())
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 行末の行ID（` ^xxxx`）を除いた後ろが空か。
fn rest_empty(after: &str) -> bool {
    let trimmed = after.trim_end_matches([' ', '\t']);
    let without_id = match trimmed.rfind(" ^") {
        Some(i)
            if trimmed.get(i + 2..).is_some_and(|id| {
                !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())
            }) =>
        {
            trimmed.get(..i).unwrap_or_default()
        }
        _ => trimmed,
    };
    without_id.trim().is_empty()
}

/// 空いているシーンIDの提案（アプリの `suggestSceneIds` と同じ）。
/// `format!("{n:0width$}")` のパニックを防ぐため、0 埋めの幅は上限 20 桁に制限し、`u64::MAX` 超過時は提案しない。
pub fn suggest_scene_ids(used: &BTreeSet<&str>, base: Option<&str>) -> Vec<String> {
    const MAX_WIDTH: usize = 20;
    let next = |prefix: &str, from: Option<u64>, width: usize| -> Option<String> {
        let width = width.min(MAX_WIDTH);
        let mut n = from?;
        loop {
            let id = format!("{prefix}{n:0width$}");
            if !used.contains(id.as_str()) {
                return Some(id);
            }
            n = n.checked_add(1)?;
        }
    };
    let mut out = Vec::new();
    if let Some(base) = base {
        let digits = base.len() - base.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let cut = base.len() - digits;
        let (prefix, number) = (
            base.get(..cut).unwrap_or_default(),
            base.get(cut..).unwrap_or_default(),
        );
        if (1..=MAX_WIDTH).contains(&digits)
            && prefix.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
            && let Ok(n) = number.parse::<u64>()
            && let Some(candidate) = next(prefix, n.checked_add(1), digits)
        {
            out.push(candidate);
        }
    }
    let numbered: Vec<&str> = used
        .iter()
        .filter_map(|id| id.strip_prefix('s'))
        .filter(|d| !d.is_empty() && d.len() <= MAX_WIDTH && d.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let max = numbered
        .iter()
        .filter_map(|d| d.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let width = numbered
        .iter()
        .map(|d| d.len())
        .max()
        .unwrap_or(3)
        .clamp(3, MAX_WIDTH);
    if let Some(fallback) = next("s", max.checked_add(1), width)
        && !out.contains(&fallback)
    {
        out.push(fallback);
    }
    out
}

/// 変数の書き方：`flag.` は省き、キャラクターの名前空間は名前で書く（本文での書き方）。
fn variable_label(project: &Project, key: &str) -> String {
    if let Some(rest) = key.strip_prefix("flag.") {
        return rest.to_owned();
    }
    match key.split_once('.') {
        Some((ns, rest)) => match project.characters.iter().find(|c| c.id == ns) {
            Some(c) => format!("{}.{rest}", c.name),
            None => key.to_owned(),
        },
        None => key.to_owned(),
    }
}

/// キャラクターを一意に解決する（曖昧な呼び名は `None` として別キャラの差分を出さない）。
fn find_character<'p>(project: &'p Project, text: &str) -> Option<&'p crate::project::Character> {
    match crate::sema::resolve_character_in(&project.characters, text) {
        crate::sema::Resolution::Found(id) => project.characters.iter().find(|c| c.id == id),
        crate::sema::Resolution::NotFound | crate::sema::Resolution::Ambiguous(_) => None,
    }
}

/// 補完の候補を作る。`text` は本文のファイルの今の中身、`offset` はカーソル（バイト位置）。
pub fn complete_at(project: &Project, ir: &Ir, text: &str, offset: usize) -> Vec<Completion> {
    let offset = offset.min(text.len());
    // CRLF（`\r\n`）の途中にカーソルがあるときは補完を出さない（`span.end == offset` の不変条件を保つ）。
    if offset > 0
        && text.as_bytes().get(offset - 1) == Some(&b'\r')
        && text.as_bytes().get(offset) == Some(&b'\n')
    {
        return Vec::new();
    }
    let Some(before_all) = text.get(..offset) else {
        return Vec::new();
    };
    let line_start = before_all.rfind('\n').map_or(0, |i| i + 1);
    let before = before_all.get(line_start..).unwrap_or_default();
    let before = before.strip_suffix('\r').unwrap_or(before);
    let after_all = text.get(offset..).unwrap_or_default();
    let after = after_all
        .split('\n')
        .next()
        .unwrap_or_default()
        .trim_end_matches('\r');
    let scenes: Vec<(&str, &str)> = ir
        .scenes
        .iter()
        .map(|s| (s.id.as_str(), s.title.as_str()))
        .collect();
    complete_line(
        project,
        &scenes,
        before,
        after,
        line_start,
        CompleteOptions::default(),
    )
}

/// 現在行のカーソル前後文字列（`before`・`after`）だけから補完の候補を作る（アプリのエディタの軽量 IPC と
/// `complete_at` の共通実装。T5-02、X11）。`line_start` を 0 にすると `span` は行頭からのバイト位置になる。
pub fn complete_line(
    project: &Project,
    scenes: &[(&str, &str)],
    before: &str,
    after: &str,
    line_start: usize,
    opts: CompleteOptions,
) -> Vec<Completion> {
    let before = before.strip_suffix('\r').unwrap_or(before);
    let after = after.strip_suffix('\r').unwrap_or(after);
    let offset = line_start + before.len();
    let mut out = Vec::new();
    let mut push = |label: String,
                    detail: String,
                    kind,
                    from: usize,
                    insert: Option<(String, Option<usize>)>| {
        let (insert, cursor) = insert.unwrap_or_else(|| (label.clone(), None));
        out.push(Completion {
            label,
            detail,
            kind,
            span: Span::new(from, offset),
            insert,
            cursor,
            action: CompletionAction::Insert,
        });
    };
    let trimmed = before.trim_start_matches([' ', '\t']);
    let indent = before.len() - trimmed.len();

    // シーン見出しの ` #` の後ろ：空いているシーンID（`## ` の空白は ` #` に数えない。アプリと同じ）。
    if trimmed.starts_with("## ")
        && let Some(hash) = trimmed.rfind(" #").filter(|h| *h >= 3)
    {
        let typed = trimmed.get(hash + 2..).unwrap_or_default();
        if typed.chars().all(is_id_char) {
            if !rest_empty(after) {
                return out;
            }
            let used: BTreeSet<&str> = scenes.iter().map(|(id, _)| *id).collect();
            let base = (!typed.is_empty()).then_some(typed);
            for id in suggest_scene_ids(&used, base) {
                if matches(&id, typed) {
                    push(
                        id,
                        "空いているシーンID".to_owned(),
                        CompletionKind::Scene,
                        offset - typed.len(),
                        None,
                    );
                }
            }
            return out;
        }
    }

    // `->` の後ろ：シーンID（コメント行は対象外。単独ジャンプまたは選択肢行だけを対象とする）。
    if !trimmed.starts_with("//")
        && let Some(arrow) = before.rfind("->")
    {
        let head = before.get(..arrow).unwrap_or_default();
        let tail = before.get(arrow + 2..).unwrap_or_default();
        let typed = tail.trim_start_matches([' ', '\t', '　']);
        let head_trimmed = head.trim_start_matches([' ', '\t']);
        let standalone = head_trimmed.is_empty();
        let choice = (head_trimmed.starts_with('-') || head_trimmed.starts_with('・'))
            && head.ends_with([' ', '\t', '　']);
        if (standalone || choice) && typed.chars().all(is_id_char) {
            for &(id, title) in scenes.iter().filter(|(id, _)| !id.starts_with("_anon_")) {
                if matches(id, typed) {
                    push(
                        id.to_owned(),
                        title.to_owned(),
                        CompletionKind::Scene,
                        offset - typed.len(),
                        None,
                    );
                }
            }
            // 打ったIDで始まるシーンが1つも無く、予約接頭辞や既存IDと重ならず、後ろに未消費の語が無いときだけ
            // スタブ作成候補を出す（アプリのみ。D047）。
            let exists_exact = scenes.iter().any(|(id, _)| *id == typed);
            if opts.allow_create_stub
                && !typed.is_empty()
                && !typed.starts_with("_anon_")
                && !exists_exact
                && rest_empty(after)
                && out.is_empty()
            {
                out.push(Completion {
                    label: typed.to_owned(),
                    detail: "新しいスタブを章の終わりに作る".to_owned(),
                    kind: CompletionKind::Scene,
                    span: Span::new(offset - typed.len(), offset),
                    insert: typed.to_owned(),
                    cursor: None,
                    action: CompletionAction::CreateStub {
                        scene_id: typed.to_owned(),
                    },
                });
            }
            return out;
        }
    }

    // 文中の `{se ` の後ろ：効果音。
    if let Some(brace) = before.rfind("{se") {
        let tail = before.get(brace + 3..).unwrap_or_default();
        let typed = tail.trim_start_matches([' ', '\t']);
        if typed.len() < tail.len() && !typed.chars().any(|c| c == '}' || c.is_whitespace()) {
            for name in &project.catalog.se {
                if matches(name, typed) {
                    push(
                        name.clone(),
                        "効果音".to_owned(),
                        CompletionKind::Asset,
                        offset - typed.len(),
                        None,
                    );
                }
            }
            return out;
        }
    }

    // 行頭の `@`：命令の名前。全角の `＠` も受け、選んだら `@` にする。
    let at = trimmed
        .strip_prefix('@')
        .or_else(|| trimmed.strip_prefix('＠'));
    if let Some(rest) = at
        && !rest.contains([' ', '\t', '　', '@', '＠'])
    {
        let typed = rest;
        for d in &DIRECTIVES {
            if matches(d.ja, typed) || matches(d.en, typed) {
                let detail = if d.ja == d.en {
                    d.args.to_owned()
                } else {
                    format!("{}　{}", d.en, d.args)
                };
                let insert = format!("@{}{}", d.ja, if d.args.is_empty() { "" } else { " " });
                push(
                    format!("@{}", d.ja),
                    detail,
                    CompletionKind::Directive,
                    line_start + indent,
                    Some((insert, None)),
                );
            }
        }
        return out;
    }

    // 命令の引数。
    if let Some(rest) = at {
        let name_end = rest.find([' ', '\t', '　']).unwrap_or(rest.len());
        let name = rest.get(..name_end).unwrap_or_default();
        let args_text = rest.get(name_end..).unwrap_or_default();
        let Some(info) = DIRECTIVES.iter().find(|d| d.ja == name || d.en == name) else {
            return out;
        };
        // 引数は空白（全角の空白も）の並びで区切る。いちばん後ろが今打っている語（空でもよい）。
        let mut parts: Vec<&str> = args_text.split([' ', '\t', '　']).collect();
        let typed = parts.pop().unwrap_or_default();
        let args: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        let from = offset - typed.len();
        let mut pick = |names: Vec<String>, detail: &str, kind: CompletionKind| {
            for n in names {
                if matches(&n, typed) {
                    push(n, detail.to_owned(), kind, from, None);
                }
            }
        };
        let characters = || {
            project
                .characters
                .iter()
                .map(|c| c.name.clone())
                .collect::<Vec<_>>()
        };
        let variables = || {
            project
                .variables
                .iter()
                .map(|v| variable_label(project, &v.key))
                .collect::<Vec<_>>()
        };
        match (info.en, args.len()) {
            ("bg", 0) => pick(
                project.catalog.backgrounds.iter().cloned().collect(),
                "背景",
                CompletionKind::Asset,
            ),
            ("show", 0) | ("hide", 0) => pick(characters(), "キャラ", CompletionKind::Character),
            ("show", 1) => {
                if let Some(c) = args.first().and_then(|a| find_character(project, a)) {
                    let names = project
                        .catalog
                        .characters
                        .get(&c.id)
                        .map(|s| s.iter().cloned().collect())
                        .unwrap_or_default();
                    pick(names, &format!("{}の差分", c.name), CompletionKind::Asset);
                }
            }
            ("show", 2) => pick(
                POSITIONS.iter().map(|p| (*p).to_owned()).collect(),
                "位置",
                CompletionKind::Keyword,
            ),
            ("bgm", 0) => {
                let mut names: Vec<String> = project.catalog.bgm.iter().cloned().collect();
                names.push(BGM_STOP.to_owned());
                pick(names, "曲名", CompletionKind::Asset);
            }
            ("se", 0) => pick(
                project.catalog.se.iter().cloned().collect(),
                "効果音",
                CompletionKind::Asset,
            ),
            ("call", 0) => pick(
                scenes
                    .iter()
                    .filter(|(id, _)| !id.starts_with("_anon_"))
                    .map(|(id, _)| (*id).to_owned())
                    .collect(),
                "シーンID",
                CompletionKind::Scene,
            ),
            ("set", 0) => pick(variables(), "変数", CompletionKind::Variable),
            ("if" | "elif", _) => {
                // 式の中の、今打っている名前。
                let word_start = args_text
                    .rfind(|c: char| c.is_whitespace() || "!=<>()&|+-*/".contains(c))
                    .map_or(0, |i| {
                        i + args_text
                            .get(i..)
                            .and_then(|s| s.chars().next())
                            .map_or(1, char::len_utf8)
                    });
                let word = args_text.get(word_start..).unwrap_or_default();
                for n in variables() {
                    if matches(&n, word) {
                        push(
                            n,
                            "変数".to_owned(),
                            CompletionKind::Variable,
                            offset - word.len(),
                            None,
                        );
                    }
                }
            }
            _ => {}
        }
        return out;
    }

    // 行頭のキャラ名：`名前「」` にする。行の後ろに文字が無いときだけ。
    let typed = trimmed;
    let forbidden = |c: char| c.is_whitespace() || "@＠#/{}\\-「」『』（）()〈〉<>".contains(c);
    if !typed.is_empty() && !typed.contains(forbidden) && rest_empty(after) {
        let (open, close) = project
            .settings
            .brackets
            .first()
            .map_or(('「', '」'), |b| (b.open, b.close));
        // 1文字の前方一致では出さない。名前・呼び名・IDとちょうど同じなら1文字でも出す。
        let hits = |candidate: &str| {
            // 長さは UTF-16 で数える（アプリと同じ）。
            candidate == typed || (typed.encode_utf16().count() >= 2 && matches(candidate, typed))
        };
        for c in &project.characters {
            let alias = c.aliases.iter().find(|a| hits(a));
            if hits(&c.name) || hits(&c.id) || alias.is_some() {
                let insert = format!("{}{open}{close}", c.name);
                let cursor = c.name.len() + open.len_utf8();
                let detail = alias.map_or_else(|| c.id.clone(), |a| format!("{a}（{}）", c.id));
                push(
                    c.name.clone(),
                    detail,
                    CompletionKind::Character,
                    line_start + indent,
                    Some((insert, Some(cursor))),
                );
            }
        }
    }
    out
}
