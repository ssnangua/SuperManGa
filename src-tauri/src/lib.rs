mod app_cache;
mod app_log;
mod archive;
mod association;
mod book_dir;
mod commands;
mod convert;
mod data_packs;
mod http;
mod instance;
mod neural_sr;
mod ocr;
mod ocr_assets;
mod open;
mod protocol;
mod state;
mod secrets;
mod system_fonts;
mod tool_process;
mod translation;
mod ui_bus;
mod update;
mod store_watch;
mod window_state;

#[cfg(windows)]
mod webview2_check;

#[cfg(target_os = "macos")]
mod macos_dock_menu;

#[cfg(windows)]
mod windows_jumplist;

use tauri::webview::PageLoadEvent;
use tauri::Manager;

use state::AppState;
use tool_process::{Bootstrap, ToolRequest, ToolSpec};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Activate an existing tool host without spinning up WebView2 / UI in this process.
    let tool_boot = tool_process::bootstrap_from_args();
    if matches!(tool_boot, Some(Bootstrap::ExitAfterActivate)) {
        return;
    }

    // Portable zip has no installer bootstrapper — fail before creating a window.
    #[cfg(windows)]
    if !webview2_check::ensure_runtime_or_prompt() {
        return;
    }

    let tool_host: Option<(ToolSpec, ToolRequest)> = match tool_boot {
        Some(Bootstrap::Run(spec, req)) => Some((spec, req)),
        Some(Bootstrap::ExitAfterActivate) => None,
        None => None,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        // Heal document theme from reader.json after HTML parses, then show.
        .on_page_load(|webview, payload| {
            let label = webview.label();
            if matches!(payload.event(), PageLoadEvent::Started) {
                if label == "main" || label == "convert" || label.starts_with("log-") {
                    if let Some(window) = webview.app_handle().get_webview_window(label) {
                        window_state::inject_ui_boot(webview.app_handle(), &window);
                    }
                }
                return;
            }
            if !matches!(payload.event(), PageLoadEvent::Finished) {
                return;
            }
            if label == "main" {
                window_state::reveal_main_window(webview.app_handle());
                return;
            }
            if label == "convert" || label.starts_with("log-") {
                if let Some(window) = webview.app_handle().get_webview_window(label) {
                    window_state::inject_ui_boot(webview.app_handle(), &window);
                }
            }
        })
        .register_asynchronous_uri_scheme_protocol("comic", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || {
                let response = protocol::respond(&app, request.uri());
                responder.respond(response);
            });
        })
        .register_asynchronous_uri_scheme_protocol("neural", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || {
                let response = protocol::neural_respond(&app, request.uri());
                responder.respond(response);
            });
        })
        .register_asynchronous_uri_scheme_protocol("cover", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || {
                let response = protocol::cover_respond(&app, request.uri());
                responder.respond(response);
            });
        })
        .setup(move |app| {
            if let Some((spec, req)) = tool_host {
                // Tool hosts are not reader instances — never claim primary or restore main.
                app_log::init(app.handle());
                store_watch::start(app.handle().clone());
                tool_process::create_host_window(app.handle(), &spec, &req)?;
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.close();
                }
                return Ok(());
            }

            // First live reader process only — secondary launches skip auto-resume.
            let _ = instance::claim_primary_instance();
            app_log::init(app.handle());
            store_watch::start(app.handle().clone());
            ui_bus::start_listener(app.handle().clone());
            if let Some(path) = open::take_launch_args() {
                *state::lock(&app.state::<AppState>().pending_open) = Some(path);
            }
            // Restore size/position/theme while still hidden (see tauri.conf visible:false).
            // Actual show happens in on_page_load → reveal_main_window.
            window_state::restore_and_show(app.handle());
            // Fallback if Finished already fired before the hook ran, or never fires.
            let reveal_handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(2_500));
                window_state::reveal_main_window(&reveal_handle);
            });
            // Taskbar / Dock “Open New Window” quick actions.
            #[cfg(target_os = "macos")]
            macos_dock_menu::install();
            #[cfg(windows)]
            windows_jumplist::install();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_cache::get_cache_dir,
            app_cache::get_default_data_dir,
            app_cache::get_reader_store_path,
            app_cache::get_history_store_path,
            app_cache::reader_store_exists,
            app_cache::history_store_exists,
            app_cache::read_reader_store,
            app_cache::patch_reader_store,
            app_cache::patch_reader_store_key,
            app_cache::read_history_store,
            app_cache::write_history_store,
            app_cache::lock_reader_json,
            app_cache::unlock_reader_json,
            app_cache::set_cache_dir,
            app_cache::migrate_cache_dir,
            app_cache::comic_cache_status,
            app_cache::clear_comic_cache,
            app_cache::cover_cache_status,
            app_cache::clear_cover_cache,
            app_cache::ocr_cache_status,
            app_cache::clear_ocr_cache,
            app_log::append_log,
            app_log::get_log_history,
            app_log::clear_logs,
            app_log::open_log_window,
            app_log::close_log_window,
            app_log::sync_log_window_ui,
            ui_bus::broadcast_reader_ui_sync,
            convert::window::open_convert_window,
            convert::window::sync_convert_window_ui,
            convert::convert_one_to_cbz,
            convert::list_convert_sources,
            commands::open_path,
            commands::try_archive_passwords,
            commands::start_measure,
            commands::measure_pages,
            commands::cancel_measure,
            commands::set_extract_priority,
            commands::load_bookmarks,
            commands::save_bookmarks,
            commands::delete_bookmarks,
            commands::save_page,
            commands::write_bytes,
            commands::page_file_info,
            commands::system_info,
            commands::take_pending_open,
            commands::is_primary_instance,
            commands::open_new_window,
            commands::get_shell_integration,
            commands::set_context_menu,
            commands::apply_file_associations,
            commands::path_stamp,
            commands::path_is_dir,
            commands::list_book_dir,
            commands::peek_book_cover,
            commands::list_book_cover_pages,
            commands::book_cover_pick_needs_extract,
            commands::begin_book_cover_pick,
            commands::peek_book_cover_page,
            commands::set_book_cover_page,
            commands::end_book_cover_pick,
            commands::file_type_icon,
            commands::copy_image_to_clipboard,
            commands::relaunch_app,
            update::check_app_update,
            update::app_update_kind,
            update::download_app_update,
            update::install_app_update,
            update::pending_app_update,
            neural_sr::models::list_image_assets,
            neural_sr::models::install_image_asset,
            neural_sr::models::remove_image_asset,
            neural_sr::cache::get_neural_cache_dir,
            neural_sr::cache::get_neural_results_dir,
            neural_sr::cache::get_runtime_cache_dir,
            neural_sr::results::neural_page_fingerprints,
            neural_sr::results::neural_results_exists,
            neural_sr::results::neural_results_status,
            neural_sr::results::clear_neural_results,
            neural_sr::runtime::neural_runtime_status,
            neural_sr::runtime::init_neural_runtime,
            neural_sr::download::test_download_proxy,
            http::set_app_network_config,
            data_packs::get_data_manifest,
            data_packs::fetch_data_manifest,
            neural_sr::infer::neural_upscale,
            neural_sr::infer::neural_result_load,
            neural_sr::infer::cancel_neural_upscale,
            ocr_assets::list_ocr_assets,
            ocr_assets::install_ocr_asset,
            ocr_assets::remove_ocr_asset,
            ocr_assets::get_ocr_cache_dir,
            ocr::ocr_translate_page,
            ocr::cancel_ocr_translate,
            translation::translate_text_cmd,
            translation::list_ai_models,
            system_fonts::list_system_fonts,
            secrets::secrets_encryption_status,
            secrets::secrets_translation_get,
            secrets::secrets_translation_set,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(
            #[allow(unused_variables)]
            |app, event| {
                if let tauri::RunEvent::WindowEvent { label, event, .. } = &event {
                    if matches!(event, tauri::WindowEvent::Destroyed) {
                        if let Some(spec) = tool_process::current_tool() {
                            if label == spec.window_label {
                                app.exit(0);
                                return;
                            }
                        }
                        if !app_log::is_log_window_label(label)
                            && label != convert::window::CONVERT_WINDOW_LABEL
                        {
                            let _ = app_log::close_log_window(app.clone(), label.clone());
                        }
                    }
                }
                #[cfg(any(target_os = "macos", target_os = "ios"))]
                if let tauri::RunEvent::Opened { urls } = &event {
                    let files: Vec<_> = urls
                        .iter()
                        .filter_map(|url| url.to_file_path().ok())
                        .collect();
                    if let Some(path) = open::first_openable(&files) {
                        open::queue_pending(app, path);
                    }
                }
                #[cfg(target_os = "macos")]
                if matches!(&event, tauri::RunEvent::Ready) {
                    if tool_process::current_tool().is_none() {
                        macos_dock_menu::install();
                    }
                }
                if matches!(&event, tauri::RunEvent::Exit)
                    && tool_process::current_tool().is_none()
                {
                    update::install_pending_on_quit();
                }
            },
        );
}
