//! Single-window Android entry point. Use the same authenticated session and
//! permission checks as the desktop without its updater, overlay or local model.
#[path = "../../../desktop/src-tauri/src/session/mod.rs"]
mod session;

#[tauri::command]
fn window_info(login: tauri::State<'_, session::Login>) -> serde_json::Value {
    serde_json::json!({"mobile":true,"glass":false,"configured":login.configured(),
        "localAi":false,"version":env!("CARGO_PKG_VERSION"),"updater":false})
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(session::Login::from_env())
        .manage(session::assistant::Jobs::default())
        .invoke_handler(tauri::generate_handler![
            window_info,
            session::sign_in,
            session::reload_workspace,
            session::read_workspace,
            session::offline::connection,
            session::offline::local_drafts,
            session::calendar::calendar,
            session::hub::hub,
            session::assistant::ai_panel,
            session::chat::room_chat,
            session::files::room_files,
            session::documents,
            session::notifications::notifications,
            session::notifications::wait_for_notification,
            session::sign_out
        ])
        .run(tauri::generate_context!())
        .expect("학생회 업무실을 실행할 수 없습니다");
}
