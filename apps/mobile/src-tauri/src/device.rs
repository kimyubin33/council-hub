//! One native challenge per approval. Never accept a WebView authentication flag
//! or expose the FCM registration token to JavaScript.
use serde_json::{Value, json};
use std::time::Duration;
use tauri::{
    AppHandle, Manager, Wry,
    plugin::{Builder, PluginHandle, TauriPlugin},
};

struct Device(PluginHandle<Wry>);

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::<Wry, ()>::new("council-device")
        .setup(|app, api| {
            app.manage(Device(
                api.register_android_plugin("org.council.workroom", "DevicePlugin")?,
            ));
            Ok(())
        })
        .build()
}

pub async fn invoke(app: &AppHandle, command: &str, body: Value) -> Result<Value, &'static str> {
    let device = app.try_state::<Device>().ok_or("DEVICE_UNAVAILABLE")?;
    let call = device.0.run_mobile_plugin_async::<Value>(command, body);
    tokio::time::timeout(
        Duration::from_secs(if command == "approve" { 90 } else { 30 }),
        call,
    )
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or("DEVICE_UNAVAILABLE")
}

pub async fn approve(app: &AppHandle) -> Result<(), &'static str> {
    let result = invoke(app, "approve", json!({})).await?;
    match result["status"].as_str() {
        Some("verified") => Ok(()),
        Some("cancelled") => Err("DEVICE_CANCELLED"),
        _ => Err("DEVICE_UNAVAILABLE"),
    }
}

pub async fn clear(app: &AppHandle) {
    let _ = invoke(app, "bind", json!({"binding":""})).await;
}
