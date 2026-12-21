//! The desktop view and the standalone preview share the same Rust renderer.
#[cfg(any(target_arch = "wasm32", test))]
mod assistant;
#[cfg(any(target_arch = "wasm32", test))]
mod bank;
#[cfg(any(target_arch = "wasm32", test))]
mod budgets;
#[cfg(any(target_arch = "wasm32", test))]
mod calendar;
#[cfg(any(target_arch = "wasm32", test))]
mod chat;
#[cfg(any(target_arch = "wasm32", test))]
mod closing;
#[cfg(any(target_arch = "wasm32", test))]
mod expenses;
#[cfg(any(target_arch = "wasm32", test))]
mod files;
#[cfg(any(target_arch = "wasm32", test))]
mod hub;
#[cfg(any(target_arch = "wasm32", test))]
mod inbox;
#[cfg(any(target_arch = "wasm32", test))]
mod ledger;
#[cfg(any(target_arch = "wasm32", test))]
mod live;
#[cfg(all(any(target_arch = "wasm32", test), not(feature = "mobile")))]
mod local_ai;
#[cfg(any(target_arch = "wasm32", test))]
mod meeting;
#[cfg(all(feature = "mobile", any(target_arch = "wasm32", test)))]
mod mobile;
#[cfg(any(target_arch = "wasm32", test))]
mod opening;
#[cfg(any(target_arch = "wasm32", test))]
mod precheck;
#[cfg(any(target_arch = "wasm32", test))]
mod receipts;
#[cfg(any(target_arch = "wasm32", test))]
mod reviews;
#[cfg(any(target_arch = "wasm32", test))]
mod rules;
#[cfg(any(target_arch = "wasm32", test))]
mod settings;
#[cfg(test)]
mod tests;
#[cfg(any(target_arch = "wasm32", test))]
mod view;

#[cfg(target_arch = "wasm32")]
mod api;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod events;
#[cfg(all(target_arch = "wasm32", not(feature = "mobile")))]
mod notifier;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    #[cfg(not(feature = "mobile"))]
    if dom::document().get_element_by_id("notifier-view").is_some() {
        notifier::start();
        return;
    }
    events::bind();
}
