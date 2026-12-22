//! Single-window Android entry point. Use the same authenticated session and
//! permission checks as the desktop without its updater, overlay or local model.
#[cfg(target_os = "android")]
mod device;
#[path = "../../../desktop/src-tauri/src/session/mod.rs"]
mod session;
#[cfg(all(target_os = "android", debug_assertions))]
mod trial;
#[cfg(not(target_os = "android"))]
#[tauri::command]
fn device_push() -> &'static str {
    "unconfigured"
}
#[cfg(target_os = "android")]
#[tauri::command]
async fn device_push(
    app: tauri::AppHandle,
    login: tauri::State<'_, session::Login>,
    term_id: core_types::TermId,
    ask: bool,
) -> Result<String, &'static str> {
    session::device_push(app, login, term_id, ask).await
}

#[tauri::command]
async fn practice_unlock(_app: tauri::AppHandle) -> Result<serde_json::Value, &'static str> {
    #[cfg(target_os = "android")]
    {
        device::invoke(&_app, "approve", serde_json::json!({"test":true})).await
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("DEVICE_UNAVAILABLE")
    }
}

#[tauri::command]
fn window_info(login: tauri::State<'_, session::Login>) -> serde_json::Value {
    serde_json::json!({"mobile":true,"glass":false,"configured":login.configured(),
        "localAi":false,"version":env!("CARGO_PKG_VERSION"),"updater":false})
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(device::plugin());
    builder
        .manage(session::Login::from_env())
        .manage(session::assistant::Jobs::default())
        .invoke_handler(tauri::generate_handler![
            window_info,
            practice_unlock,
            device_push,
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
