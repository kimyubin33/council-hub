//! A single bridge for named Tauri commands. A regular browser can only run the demo.
use js_sys::{Function, Promise, Reflect};
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

fn invoke() -> Option<Function> {
    let mut obj = JsValue::from(web_sys::window()?);
    for key in ["__TAURI__", "core", "invoke"] {
        obj = Reflect::get(&obj, &key.into()).ok()?;
    }
    obj.dyn_into().ok()
}
pub fn desktop() -> bool {
    invoke().is_some()
}

pub async fn call(name: &str, payload: Value) -> Result<Value, String> {
    let generic = "앱과 통신할 수 없습니다. 다시 시도해 주세요.";
    let args = js_sys::JSON::parse(&payload.to_string()).map_err(|_| generic)?;
    let result = invoke()
        .ok_or(generic)?
        .call2(&JsValue::NULL, &name.into(), &args)
        .map_err(|_| generic)?;
    let value = JsFuture::from(Promise::resolve(&result))
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| generic.to_owned()))?;
    if value.is_undefined() || value.is_null() {
        Ok(Value::Null)
    } else {
        serde_wasm_bindgen::from_value(value).map_err(|_| generic.to_owned())
    }
}
