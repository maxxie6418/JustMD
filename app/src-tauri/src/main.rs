#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    let commands: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        commands::document_core_status,
        commands::open_document,
        commands::new_document,
        commands::list_recent_documents,
        commands::open_recent_document,
        commands::open_dropped_document,
        commands::open_workspace,
        commands::open_workspace_document,
        commands::show_offline_html,
        commands::position_offline_html,
        commands::hide_offline_html,
        commands::set_document_tab_mode,
        commands::activate_document_tab,
        commands::close_document_tab,
        commands::discard_and_close,
        commands::document_source,
        commands::document_preview,
        commands::preview_chunk,
        commands::instant_layout,
        commands::instant_page,
        commands::apply_source_edits,
        commands::document_disk_status,
        commands::ignore_external_change,
        commands::compare_external_change,
        commands::reload_external_change,
        commands::save_document,
        commands::save_conflict_copy,
        commands::open_preview_link,
        #[cfg(all(windows, target_arch = "x86_64"))]
        commands::check_app_update,
        #[cfg(all(windows, target_arch = "x86_64"))]
        commands::download_app_update,
        #[cfg(all(windows, target_arch = "x86_64"))]
        commands::install_app_update,
    ];
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(commands::DocumentsState::default())
        .manage(commands::RecentDocuments::default())
        .manage(commands::WorkspaceState::default())
        .on_window_event(commands::confirm_unsaved_close)
        .on_window_event(commands::route_document_drop)
        .invoke_handler(move |invoke| {
            if invoke.message.webview().label() != "main" {
                invoke.resolver.reject("此阅读视图没有应用命令权限。");
                return true;
            }
            commands(invoke)
        });
    #[cfg(windows)]
    let builder = builder.manage(commands::OfflineHtmlState::default());
    let context = tauri::generate_context!();
    #[cfg(all(windows, target_arch = "x86_64"))]
    let builder = if commands::updates_configured(context.config()) {
        builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .manage(commands::AppUpdates::default())
    } else {
        builder
    };
    builder.run(context).expect("failed to run JustMD");
}
