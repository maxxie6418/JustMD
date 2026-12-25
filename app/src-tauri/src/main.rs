#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
#[cfg(windows)]
mod placement;

use tauri::Manager;

fn main() {
    let commands: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        commands::document_core_status,
        commands::open_default_apps,
        #[cfg(windows)]
        commands::read_clipboard_text,
        commands::open_document,
        commands::new_document,
        commands::document_storage::save_draft,
        commands::unsaved_documents,
        commands::list_recent_documents,
        commands::open_recent_document,
        commands::open_dropped_document,
        commands::open_initial_drop,
        commands::open_workspace,
        commands::document_resources::choose_document_image,
        commands::document_resources::document_image,
        commands::document_resources::read_wiki_note,
        commands::document_resources::open_wiki_note,
        commands::open_workspace_document,
        commands::show_offline_html,
        commands::position_offline_html,
        commands::hide_offline_html,
        commands::set_document_tab_mode,
        commands::activate_document_tab,
        commands::close_document_tab,
        commands::complete_window_close,
        commands::document_source,
        commands::document_table,
        commands::document_table_insertion,
        commands::export_document,
        commands::document_outline,
        commands::document_preview,
        commands::document_search_html,
        commands::preview_chunk,
        commands::instant_layout,
        commands::instant_page,
        commands::apply_source_edits,
        commands::document_storage::document_disk_status,
        commands::document_storage::ignore_external_change,
        commands::document_storage::compare_external_change,
        commands::document_storage::reload_external_change,
        commands::document_storage::save_document,
        commands::document_storage::save_conflict_copy,
        commands::open_preview_link,
        #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
        commands::check_app_update,
        #[cfg(all(windows, target_arch = "x86_64", feature = "portable"))]
        commands::portable_update::check_portable_update,
        #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
        commands::download_app_update,
        #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
        commands::install_app_update,
    ];
    let sessions = commands::WindowSessions::default();
    sessions
        .register_main()
        .expect("failed to register main window");
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(commands::RecentDocuments::default())
        .manage(sessions)
        .setup(|_app| {
            #[cfg(windows)]
            if let Some(window) = _app.get_window("main") {
                placement::restore(&window);
                window.show()?;
            }
            Ok(())
        })
        .on_window_event(commands::route_window_close)
        .on_window_event(commands::route_document_drop)
        .on_webview_event(commands::route_webview_document_drop)
        .on_window_event(commands::release_window_session)
        .invoke_handler(move |invoke| {
            let webview = invoke.message.webview();
            let window = webview.window();
            if webview.label() != window.label()
                || !window
                    .state::<commands::WindowSessions>()
                    .contains(window.label())
            {
                invoke.resolver.reject("此阅读视图没有应用命令权限。");
                return true;
            }
            commands(invoke)
        });
    let context = tauri::generate_context!();
    #[cfg(windows)]
    let context = {
        let mut context = context;
        context.config_mut().app.windows[0].visible = false;
        context
    };
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    let builder = if commands::updates_configured(context.config()) {
        builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .manage(commands::AppUpdates::default())
    } else {
        builder
    };
    let app = builder.build(context).expect("failed to build JustMD");
    #[cfg(target_os = "macos")]
    app.run(|handle, event| {
        if let tauri::RunEvent::Opened { urls } = event
            && let Err(error) = commands::open_finder_files(handle, urls)
        {
            eprintln!("无法打开 Finder 文件（{error}）");
        }
    });
    #[cfg(not(target_os = "macos"))]
    app.run(|_, _| {});
}
