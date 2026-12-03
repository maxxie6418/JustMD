#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(commands::DocumentsState::default())
        .invoke_handler(tauri::generate_handler![
            commands::document_core_status,
            commands::open_markdown,
            commands::document_source,
            commands::document_preview,
            commands::preview_chunk,
            commands::apply_source_edits,
            commands::open_preview_link,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run JustMD");
}
