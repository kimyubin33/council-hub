#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(feature = "local-ai")]
mod local_ai;
mod notifier;
mod ocr;
mod session;
#[cfg(all(windows, target_arch = "x86_64"))]
mod updates;

use serde::Deserialize;
use tauri::{Manager, Window};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WindowAction {
    Minimize,
    Maximize,
    Close,
    Drag,
    Resize,
    IsMaximized,
}

#[tauri::command]
fn window_action(window: Window, action: WindowAction) -> Result<bool, String> {
    let perform = || -> tauri::Result<bool> {
        use WindowAction::*;
        match action {
            Minimize => window.minimize()?,
            Maximize if window.is_maximized()? => window.unmaximize()?,
            Maximize => window.maximize()?,
            Close => {
                window.close()?;
                return Ok(false);
            }
            Drag => window.start_dragging()?,
            Resize => window.start_resize_dragging(tauri_runtime::ResizeDirection::SouthEast)?,
            IsMaximized => {}
        }
        window.is_maximized()
    };
    perform().map_err(|_| "창 동작을 실행할 수 없습니다.".to_owned())
}

#[derive(Default)]
struct Glass(std::sync::OnceLock<bool>);

#[tauri::command]
fn window_info(
    window: Window,
    glass: tauri::State<'_, Glass>,
    login: tauri::State<'_, session::Login>,
) -> serde_json::Value {
    // A webview can request its configuration before setup finishes. Register
    // the state on the builder and apply effects once, on the main window only.
    let enabled = window.label() == "main" && *glass.0.get_or_init(|| install_glass(&window));
    serde_json::json!({"glass":enabled, "configured":login.configured(),"localAi":cfg!(feature="local-ai"),
        "version":env!("CARGO_PKG_VERSION"),"updater":cfg!(all(windows,target_arch="x86_64"))})
}

fn install_glass(window: &Window) -> bool {
    #[cfg(target_os = "windows")]
    let effects = tauri::window::EffectsBuilder::new()
        .effect(tauri::window::Effect::Acrylic)
        .color(tauri::window::Color(23, 24, 23, 205))
        .build();
    #[cfg(target_os = "macos")]
    let effects = tauri::window::EffectsBuilder::new()
        .effect(tauri::window::Effect::HudWindow)
        .build();
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        window.set_effects(effects).is_ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = window;
        false
    }
}

fn main() {
    let builder = tauri::Builder::default();
    #[cfg(all(windows, target_arch = "x86_64"))]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .manage(Glass::default())
        .manage(session::Login::from_env())
        .manage(session::assistant::Jobs::default())
        .manage(notifier::Desk::default())
        .setup(|app| {
            #[cfg(all(windows, target_arch = "x86_64"))]
            updates::start(app);
            #[cfg(feature = "local-ai")]
            app.manage(local_ai::Setup::default());
            let window = app
                .get_webview_window("main")
                .ok_or("Missing main window")?;
            if let Some(monitor) = window.current_monitor()? {
                let area = monitor
                    .work_area()
                    .size
                    .to_logical::<f64>(monitor.scale_factor());
                if area.width < 1440.0 || area.height < 900.0 {
                    window.set_size(tauri::LogicalSize::new(
                        area.width.clamp(1100.0, 1440.0),
                        area.height.clamp(700.0, 900.0),
                    ))?;
                    window.center()?;
                }
            }
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Destroyed) {
                    handle.exit(0);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            window_action,
            window_info,
            #[cfg(all(windows, target_arch = "x86_64"))]
            updates::update_status,
            #[cfg(feature = "local-ai")]
            local_ai::local_ai,
            notifier::notifier_sync,
            notifier::notifier_wait,
            notifier::notifier_preview,
            notifier::notifier_display,
            notifier::notifier_click,
            notifier::notifier_take,
            session::sign_in,
            session::google::google_available,
            session::google::google_cancel,
            session::google::google_link,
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
            ocr::receipt_text,
            session::notifications::notifications,
            session::notifications::wait_for_notification,
            session::sign_out
        ])
        .run(tauri::generate_context!())
        .expect("학생회 업무실을 실행할 수 없습니다");
}
