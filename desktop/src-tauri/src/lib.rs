#![allow(dead_code)]

pub mod engine;

pub fn run() {
    tauri::Builder::default()
        .manage(engine::AppState::new())
        .invoke_handler(tauri::generate_handler![
            engine::init,
            engine::open_collection,
            engine::init_project_here,
            engine::refresh,
            engine::set_env,
            engine::save_env,
            engine::duplicate_env,
            engine::load_request,
            engine::save_request,
            engine::new_request,
            engine::delete_request,
            engine::send_request,
            engine::run_all,
            engine::git_commit,
            engine::export_postman,
            engine::import_pick_file,
            engine::import_curl_text,
            engine::import_bruno,
            engine::fetch_spec,
            engine::introspect,
            engine::snippet,
            engine::golden_diff,
            engine::pick_upload_file,
            engine::start_mock,
            engine::stop_mock,
            engine::list_mocks,
            engine::get_settings,
            engine::save_settings,
            engine::delete_workspace,
            engine::history_curl,
            engine::duplicate_request,
            engine::reveal_path,
            engine::delete_env,
            engine::get_env_vars,
            engine::validate_curl,
            engine::clear_history,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Brutus");
}
