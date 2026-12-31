//! 大きなスタック（64MB）のスレッドで作品解析・索引生成・表示用サマリ構築を行う補助。

use std::thread;

use scn_core::assist::{self, scene_chars, scene_options};
use scn_core::check::{check, overflow};
use scn_core::index::build_index;
use scn_core::ir::{Edge, IrDiagnostic, IrMeta};
use scn_core::{ChapterTitle, Project, Span, analyze, analyze_with_chapters};
use serde::Serialize;
use serde_json::Value;

use crate::state::ANALYZE_STACK_SIZE;

/// シーンの一覧の1つ（IRのシーンから命令列を除いたもの）。
#[derive(Serialize)]
struct SceneSummary<'a> {
    id: &'a str,
    title: &'a str,
    pub(crate) file: &'a str,
    span: Span,
    meta: &'a IrMeta,
    is_stub: bool,
    /// 表示する文字の数（D047）。
    chars: usize,
    /// 選択肢の数（プロット表示のカード。T4-34）。
    choices: usize,
}

/// 表示に必要なデータ（D042）。フロントの型は `app/src/core/types.ts` の `Summary`。
#[derive(Serialize)]
struct Summary<'a> {
    start_scene: Option<&'a str>,
    scenes: Vec<SceneSummary<'a>>,
    /// 章ごとの見出し（本文の画面のシーン一覧。T4-18）。
    chapters: &'a [ChapterTitle],
    edges: &'a [Edge],
    /// 解析の診断と、はみ出し（W203）。はみ出しは書いている最中に波線を引くため、入力が止まるたびに出す（D047）。
    diagnostics: Vec<&'a IrDiagnostic>,
    /// 企画書の想定文字数（`concept.md` の `volume.chars`。執筆進捗バー用。T5-11、D099）。
    target_chars: Option<u64>,
}

/// 解析の結果（JSONにしたもの）。
pub(crate) struct Analyzed {
    pub(crate) summary: Value,
    /// 検証の段階1の診断（はみ出しは `summary` に入れるので除く）。
    pub(crate) checks: Option<Value>,
    /// 依頼されたシーンの情報（文脈パネル）。
    pub(crate) scene: Option<Value>,
}

pub(crate) fn to_json<T: Serialize>(value: &T, what: &str) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("{what}をJSONにできません：{e}"))
}

/// 大きなスタックのスレッドで解析し、表示に必要なデータと、`with_checks` なら検証の段階1の診断と、
/// `scene` があればそのシーンの情報を返す。
///
/// 入れ子の深いIRは、作るのも、索引を作るのも、捨てるのも深く再帰する。IRはこのスレッドの中で捨て、
/// 外へは平らな値だけを返す。
pub(crate) fn analyze_summary(
    project: &Project,
    with_checks: bool,
    scene: Option<&str>,
) -> Result<Analyzed, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("analyze".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let (ir, chapters) = analyze_with_chapters(project);
                let overflow = overflow(project, &ir);
                let summary = to_json(
                    &Summary {
                        start_scene: ir.start_scene.as_deref(),
                        chapters: &chapters,
                        scenes: ir
                            .scenes
                            .iter()
                            .map(|s| SceneSummary {
                                id: &s.id,
                                title: &s.title,
                                file: &s.file,
                                span: s.span,
                                meta: &s.meta,
                                is_stub: s.is_stub,
                                chars: scene_chars(&s.ops),
                                choices: scene_options(&s.ops),
                            })
                            .collect(),
                        edges: &ir.edges,
                        diagnostics: ir.diagnostics.iter().chain(&overflow).collect(),
                        target_chars: project.concept.as_ref().and_then(|c| c.volume_chars),
                    },
                    "解析の結果",
                )?;
                let index = (with_checks || scene.is_some()).then(|| build_index(project, &ir));
                let checks = match (&index, with_checks) {
                    (Some(index), true) => {
                        let checks: Vec<_> = check(project, &ir, index)
                            .into_iter()
                            .filter(|d| d.code != "W203")
                            .collect();
                        Some(to_json(&checks, "検証の結果")?)
                    }
                    _ => None,
                };
                let scene = match (&index, scene) {
                    (Some(index), Some(id)) => {
                        // アウトライン（シーン一覧。T4-18、U14）を添える。
                        let mut info =
                            to_json(&assist::scene_info(project, index, id), "シーンの情報")?;
                        info["outline"] = to_json(&assist::scene_outline(&ir, id), "アウトライン")?;
                        Some(info)
                    }
                    _ => None,
                };
                Ok(Analyzed {
                    summary,
                    checks,
                    scene,
                })
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
}

/// 書き出しと通読の IR。`ai_drafts` が偽なら、AI下書きのシーンの台詞と地の文を省く（T3-9、D070）。
pub(crate) fn export_ir(project: &Project, ai_drafts: bool) -> scn_core::Ir {
    let ir = analyze(project);
    if ai_drafts {
        ir
    } else {
        scn_core::ai::without_ai_drafts(&ir)
    }
}

/// 大きなスタックのスレッドで解析して、`f` に渡す。
pub(crate) fn with_ir<T: Send>(
    project: &Project,
    f: impl FnOnce(&scn_core::Ir) -> Result<T, String> + Send,
) -> Result<T, String> {
    with_export_ir(project, true, f)
}

/// [`with_ir`] で、AI下書きを含めるかを選ぶ（T3-9）。
pub(crate) fn with_export_ir<T: Send>(
    project: &Project,
    ai_drafts: bool,
    f: impl FnOnce(&scn_core::Ir) -> Result<T, String> + Send,
) -> Result<T, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("route".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || f(&export_ir(project, ai_drafts)))
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
}

/// 大きなスタックのスレッドで解析して索引を作り、`f` に渡す（IRはこのスレッドの中で捨てる）。
pub(crate) fn with_index<T: Send>(
    project: &Project,
    f: impl FnOnce(&scn_core::Ir, &scn_core::index::Index) -> Result<T, String> + Send,
) -> Result<T, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("index".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(project);
                let index = build_index(project, &ir);
                f(&ir, &index)
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
}
