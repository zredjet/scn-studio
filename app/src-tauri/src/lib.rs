//! scn-studio のデスクトップアプリ（Tauri）。
//!
//! コマンドは薄く保ち、処理は scn-core に置く（`.claude/rules/rust.md`）。開いている作品フォルダは
//! コアの `Workspace` が持ち、ファイルを読み書きするのはコアだけにする。フロントには任意のパスを読ませない。
//!
//! 入力が止まるたびに渡すのは、表示に必要なデータ（診断、シーンの一覧、辺）だけにする（D042）。命令列（IR全体）は
//! 渡さない（プレビューの画面を開いているときだけ `preview_data` で渡す）。検証の段階1は、開いたとき・保存したとき・外部の変更を取り込んだときに行う。

mod ai;
mod ai_auto;
mod ai_batch;
mod ai_production;
mod analyze;
mod export;
mod prefs;
mod production;
mod review;
mod settings;
mod state;
mod story;

use tauri::{Emitter, Manager};

pub(crate) use analyze::{
    Analyzed, analyze_summary, export_ir, to_json, with_export_ir, with_index, with_ir,
};
pub(crate) use prefs::{measuring, remember_recent};
pub(crate) use state::{
    AI_WINDOW, ANALYZE_STACK_SIZE, AiRunGuard, AppState, AutoGuard, AutoTarget, PREVIEW_WINDOW,
    brackets, cancel_runs_for_window, json_response, locked, open_workspace, refuse_during_auto,
    refuse_notes_during_branch_auto, refuse_settings_during_auto, title_of,
    verify_workspace_session, verify_workspace_session_required,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        // メインウィンドウを閉じたら、プレビューのウィンドウも閉じて終える。プレビューのウィンドウを閉じたら、
        // メインウィンドウに通知する（再生をメインウィンドウの画面に戻す）。
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                if window.label() == "main" {
                    window.app_handle().exit(0);
                } else if window.label() == PREVIEW_WINDOW {
                    let _ = window
                        .app_handle()
                        .emit_to("main", "preview-window-closed", ());
                } else if window.label() == AI_WINDOW {
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    cancel_runs_for_window(&state, AI_WINDOW);
                    state::clear_prepared_for_window(&state, AI_WINDOW);
                    if let Ok(mut ctx) = state.ai_context.lock() {
                        *ctx = None;
                    }
                    let _ = app.emit_to("main", "ai-window-closed", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            story::open_project,
            story::create_project,
            story::parse_buffer,
            story::save_file,
            story::reload_file,
            story::keep_mine,
            story::merge_view,
            story::apply_merge,
            story::merge_source,
            story::add_chapter,
            story::add_stub,
            story::edit_scene_card,
            story::move_scene_preview,
            story::move_scene,
            story::delete_stub_preview,
            story::delete_stub,
            story::restore_files,
            settings::read_synopses,
            settings::write_synopsis,
            ai::adopt::write_plot_draft,
            ai::adopt::adopt_plot_draft,
            story::add_flow_edge,
            story::symbol_at,
            story::editor_complete,
            story::editor_definition,
            story::editor_hover,
            story::file_history,
            story::history_story_diff,
            story::rename_preview,
            story::stub_preview,
            story::flow_edge_preview,
            story::story_search_ranges,
            story::apply_rename,
            story::rename_chapter,
            story::delete_chapter,
            story::route_stats,
            story::scene_info,
            settings::read_bible,
            settings::entry_usage,
            settings::set_entry_field,
            settings::set_entry_body,
            settings::write_entry_source,
            settings::create_entry,
            settings::type_text,
            settings::edit_type,
            settings::create_type,
            settings::create_relationship,
            settings::type_templates,
            settings::read_ideas,
            settings::create_idea,
            settings::promote_idea,
            settings::read_concept,
            settings::create_concept,
            settings::read_variables,
            settings::write_variables,
            settings::set_variable_field,
            settings::add_variable,
            export::preview_data,
            export::script_sheet,
            export::playthrough,
            export::ai_lines,
            export::export_provenance,
            ai::connections::ai_connections,
            ai::connections::set_ai_override,
            ai::connections::set_ai_role_profile,
            ai::connections::set_ai_active_connection,
            ai::connections::clear_ai_task_connections,
            ai::tasks::set_ai_task_connection,
            settings::write_concept_draft,
            settings::write_entries_draft,
            settings::adopt_field_proposal,
            settings::adopt_field_proposals,
            settings::append_concept_ending,
            settings::create_ai_entry_only,
            settings::undo_created_entry,
            settings::restore_bible_files,
            settings::history_entry_diff,
            settings::restore_entry_fields_from_history,
            settings::snapshot_entry,
            settings::entry_impact_scope,
            ai::connections::set_ai_cloud_allowed,
            ai::connections::set_ai_cloud_confirm,
            ai::connections::set_ai_key,
            ai::connections::delete_ai_key,
            ai::connections::ai_test,
            ai::connections::ai_models,
            ai::connections::set_ai_via,
            settings::add_ai_ideas,
            settings::add_task_template,
            ai::connections::ai_cli_check,
            settings::project_settings,
            settings::set_project_settings,
            ai::tasks::cancel_ai,
            ai::tasks::ai_tasks,
            ai::tasks::ai_prepare,
            ai::tasks::ai_run,
            ai::history::ai_history_list,
            ai::history::ai_history_get,
            ai::history::ai_history_delete,
            ai::history::ai_history_clear,
            ai::compare::ai_compare_prepare,
            ai::compare::ai_compare_run_slot,
            ai_batch::ai_batch_plan,
            ai_batch::ai_batch_run,
            ai_batch::ai_batch_load,
            ai_batch::ai_batch_clear,
            ai_production::ai_translate_batch_load,
            ai_production::ai_translate_batch_plan,
            ai_production::ai_translate_batch_run,
            ai_production::ai_translate_batch_clear,
            ai_production::ai_translate_batch_mark,
            ai::adopt::proposal_files,
            ai::adopt::view_proposals,
            ai::adopt::adopt_proposals,
            ai::adopt::write_ai_draft,
            ai::adopt::replace_ai_draft,
            ai::adopt::resolve_diagnostic_fix,
            ai::adopt::apply_w406_quickfix,
            ai::adopt::adopt_branch_proposal,
            ai::adopt::write_ai_skeleton,
            ai::adopt::summary_drift,
            ai::adopt::set_scene_summary,
            ai::adopt::restore_scene_summary_cache,
            ai::adopt::ai_summarize,
            review::read_review_summary,
            review::mark_scene_reviewed,
            review::scene_summary_impact,
            review::static_scenes_report,
            review::prepare_story_skeletons,
            review::ai_story_skeletons,
            review::preview_story_skeleton_adoption,
            review::adopt_story_skeleton,
            ai_auto::ai_auto,
            ai_auto::ai_branches,
            ai_auto::ai_branch_diff,
            ai_auto::ai_branch_merge,
            ai_auto::ai_branch_delete,
            export::export_script,
            export::export_renpy,
            export::export_tyrano,
            export::export_utage,
            export::book_settings,
            export::export_book,
            export::export_plugins,
            export::export_plugin,
            settings::asset_list,
            settings::asset_location,
            settings::reveal_project,
            export::route_at,
            export::route_to_scene,
            export::mini_stage_assets,
            export::scene_entry_stage,
            export::reading_choices,
            export::read_route,
            export::export_text,
            export::open_preview_window,
            export::take_preview_request,
            production::read_comments,
            production::set_comment,
            production::adopt_comments,
            production::list_i18n_languages,
            production::read_translations,
            production::create_language,
            production::set_translation,
            production::adopt_translations,
            production::restore_production_file,
            production::translation_status,
            production::resolve_voice,
            production::current_project_snapshot,
            production::open_ai_window,
            production::read_ai_context,
            production::sync_ai_context,
            production::notify_ai_window_mutation,
            production::notify_ai_window_navigate,
            settings::add_catalog_entries,
            settings::assign_asset_file,
            settings::import_and_assign_asset_file,
            settings::export_orders,
            story::scene_graph,
            story::project_overview,
            story::relation_graph,
            story::read_layout,
            story::write_layout,
            prefs::recent_projects,
            prefs::view_modes,
            prefs::set_view_mode,
            prefs::dev_settings,
            prefs::dev_report
        ])
        .run(tauri::generate_context!())
        .expect("Tauriのアプリを起動できません");
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::thread;

    use scn_core::Project;
    use serde_json::Value;

    use super::*;

    /// Windows の長いパスの接頭辞を外す（T3-1、R191）。
    #[test]
    fn plain_paths() {
        assert_eq!(
            settings::plain_path(Path::new(r"\\?\C:\作品\assets")),
            PathBuf::from(r"C:\作品\assets")
        );
        assert_eq!(
            settings::plain_path(Path::new(r"\\?\UNC\server\share\a")),
            PathBuf::from(r"\\server\share\a")
        );
        assert_eq!(
            settings::plain_path(Path::new("/Users/me/assets")),
            PathBuf::from("/Users/me/assets")
        );
    }

    /// 入れ子の深い本文でも、解析と直列化と破棄が落ちない。Windowsのメインスレッド（1MB）を模して、
    /// スタックが1MBのスレッドから呼ぶ。
    #[test]
    fn deep_nesting_on_small_caller_stack() {
        let mut text = String::from("## a #s1\n");
        for _ in 0..1000 {
            text.push_str("@if a\n");
        }
        let project = Project {
            files: vec![scn_core::project::SourceFile {
                path: "story/a.scn".into(),
                text,
            }],
            ..Project::default()
        };
        let (summary, checks, scene) = thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || {
                analyze_summary(&project, true, Some("s1")).map(|a| (a.summary, a.checks, a.scene))
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(summary["scenes"].as_array().unwrap().len(), 1);
        assert!(checks.is_some());
        assert_eq!(scene.unwrap()["scene"], "s1");
    }

    /// 渡すのは表示に必要なデータだけで、命令列（`ops`）を含まない（D042）。
    #[test]
    fn summary_has_no_ops() {
        let project = scn_core::load_project(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago"),
        )
        .unwrap();
        let Analyzed {
            summary,
            checks,
            scene,
        } = analyze_summary(&project, false, None).unwrap();
        assert!(scene.is_none());
        assert_eq!(summary["scenes"].as_array().unwrap().len(), 13);
        assert!(summary["scenes"][0].get("ops").is_none());
        assert_eq!(summary["edges"].as_array().unwrap().len(), 12);
        assert_eq!(summary["start_scene"], "s010");
        // シーンごとの文字数を持つ（D047）。
        assert!(summary["scenes"][0]["chars"].as_u64().unwrap() > 0);
        assert!(checks.is_none());
        // 章の見出し（T4-18）。
        assert_eq!(summary["chapters"][0]["file"], "story/chapter01.scn");
        assert_eq!(summary["chapters"][0]["title"], "第1章 放課後");
        // シーンの情報にアウトラインを添える（T4-18）。
        let Analyzed { scene, .. } = analyze_summary(&project, false, Some("s012")).unwrap();
        let outline = &scene.unwrap()["outline"];
        assert_eq!(outline.as_array().unwrap().len(), 4);
        assert_eq!(outline[0]["kind"], "direction");
    }

    /// はみ出し（W203）は、入力が止まるたびの診断（summary）に入れ、検証の段階1（checks）からは除く（D047）。
    #[test]
    fn overflow_in_summary_not_in_checks() {
        let project = scn_core::load_project(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/scn-core/tests/fixtures/check/overflow"),
        )
        .unwrap();
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None).unwrap();
        let codes = |v: &Value| -> Vec<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|d| d["code"].as_str().unwrap().to_owned())
                .collect()
        };
        assert!(codes(&summary["diagnostics"]).contains(&"W203".to_owned()));
        assert!(!codes(&checks.unwrap()).contains(&"W203".to_owned()));
    }
}
