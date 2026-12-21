//! Persistent listeners are attached only once. Replacing a view never leaks a listener.
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{Document, Event, EventTarget, HtmlDialogElement, HtmlElement, HtmlInputElement};

pub fn window() -> web_sys::Window {
    web_sys::window().unwrap_throw()
}
pub fn document() -> Document {
    window().document().unwrap_throw()
}
pub fn by(id: &str) -> HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_throw()
        .unchecked_into()
}
pub fn input(id: &str) -> HtmlInputElement {
    by(id).unchecked_into()
}
pub fn dialog() -> HtmlDialogElement {
    by("modal").unchecked_into()
}
pub fn visible(id: &str, show: bool) {
    by(id).set_hidden(!show);
}
pub fn label(id: &str, s: &str) {
    by(id).set_text_content(Some(s));
}
pub fn attr(id: &str, name: &str, value: &str) {
    let _ = by(id).set_attribute(name, value);
}
pub fn class(id: &str, name: &str, on: bool) {
    let _ = by(id).class_list().toggle_with_force(name, on);
}
pub fn focus(id: &str) {
    let _ = by(id).focus();
}
pub fn notice(id: &str, s: &str) {
    label(id, s);
    visible(id, !s.is_empty());
}
pub fn wide() -> bool {
    !cfg!(feature = "mobile")
        && window()
            .match_media("(min-width:1280px)")
            .ok()
            .flatten()
            .is_some_and(|m| m.matches())
}
// Replacing a form (e.g. when attaching a quote) can synchronously fire a
// second change event on the field losing focus. Allow nested dispatch.
pub fn listen(target: &EventTarget, name: &str, handler: impl Fn(Event) + 'static) {
    let cb = Closure::wrap(Box::new(handler) as Box<dyn Fn(Event)>);
    target
        .add_event_listener_with_callback(name, cb.as_ref().unchecked_ref())
        .unwrap_throw();
    cb.forget();
}
