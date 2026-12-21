//! Camera lifetime follows the receipt dialog and session. The browser retains
//! the full-resolution Blob until the user confirms the original for upload.
use super::*;
use crate::{
    receipts::{
        REVIEW_FIELDS,
        photo::{self, Choice},
    },
    view::plain,
};
use wasm_bindgen::{JsValue, prelude::wasm_bindgen};

#[wasm_bindgen(raw_module = "./camera.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name=openCamera)]
    async fn open_camera() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn photograph(sample: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name=drawPhoto)]
    fn draw_photo(x: f64, y: f64, w: f64, h: f64);
    #[wasm_bindgen(catch,js_name=sourceBytes)]
    async fn source_bytes() -> Result<JsValue, JsValue>;
    fn discard();
}

#[derive(Default)]
pub(super) struct State {
    preset: Option<ExpenseId>,
    choices: Vec<Choice>,
    crop: Option<[f64; 4]>,
    sample: bool,
    original: bool,
}

fn demo() -> bool {
    VIEW.with_borrow(|v| v.as_ref().is_some_and(|v| v.account.demo()))
}
pub(super) fn active() -> bool {
    PANEL.with_borrow(|p| p.camera.is_some())
}
pub(super) fn clear() {
    discard();
    if let Some(canvas) = document().get_element_by_id("cam-preview") {
        canvas.remove();
    }
}
fn page(title: &str, html: impl AsRef<str>) {
    show(
        title,
        format!(r#"<div class="cam">{}</div>"#, html.as_ref()),
    )
}
fn start(preset: Option<ExpenseId>) {
    clear();
    SEQ.set(SEQ.get().wrapping_add(1));
    PANEL.with_borrow_mut(|p| {
        p.camera = Some(State {
            preset,
            ..Default::default()
        });
        p.retry = None;
        p.file = None;
    });
    let extra = if demo() {
        r#"<button id="cam-sample">예시 영수증으로 연습</button><small>체험 모드에서는 사진과 입력값을 저장하거나 전송하지 않습니다.</small>"#
    } else if preset.is_some() {
        r#"<button id="cam-file">사진·전자 원본 파일 선택</button>"#
    } else {
        ""
    };
    page(
        "영수증 촬영",
        format!(
            r#"<span class="cam-step">촬영 준비</span>
    <h3>네 모서리가 모두 보이게 놓아 주세요</h3>
    <p>어두운 바닥에 영수증 한 장만 놓고 위에서 수평으로 찍으세요. 그림자와 반사광을 피하면 글자가 잘 보입니다.</p>
    <p>미리보기에서 여백을 자동으로 자릅니다. 등록할 때는 주변까지 담긴 원본을 보내므로 개인정보가 함께 찍히지 않도록 주의하세요.</p>
    <button class="primary" id="cam-open">카메라 열기</button>{extra}"#
        ),
    );
}
fn open() {
    page(
        "영수증 촬영",
        r#"<div class="cam-frame"><video autoplay muted playsinline id="cam-video"></video></div>
    <p id="cam-status" role="status">카메라 사용을 허용해 주세요.</p>
    <button class="primary" id="cam-shoot" disabled>촬영</button>
    <button id="cam-open" hidden>카메라 다시 열기</button>
    <button id="cam-retake">촬영 준비로 돌아가기</button>"#,
    );
    let seq = SEQ.get();
    spawn_local(async move {
        let opened = open_camera().await;
        if !current(seq) || document().get_element_by_id("cam-video").is_none() {
            return;
        }
        if opened.is_err() {
            visible("cam-open", true);
            visible("cam-shoot", false);
            label(
                "cam-status",
                "카메라를 열 수 없습니다. 다른 앱의 카메라를 닫고 설정에서 카메라 권한을 확인하세요.",
            );
        } else {
            let _ = by("cam-shoot").remove_attribute("disabled");
            label(
                "cam-status",
                "네 모서리와 글씨가 선명하게 보이면 촬영하세요.",
            );
        }
    });
}

fn retry(reason: &str) {
    clear();
    page(
        "다시 촬영해 주세요",
        format!(
            r#"<p>{reason}</p><button id="cam-open" class="primary">다시 촬영</button><button id="cam-retake">촬영 준비로 돌아가기</button>"#
        ),
    );
}
fn shoot(sample: bool) {
    if !sample {
        attr("cam-shoot", "disabled", "");
        label("cam-status", "테두리와 글씨를 확인하고 있습니다.");
    }
    let seq = SEQ.get();
    spawn_local(async move {
        let result = photograph(sample).await;
        if !current(seq) {
            return;
        }
        let Ok(data) = result else {
            return retry("사진을 읽지 못했습니다. 카메라를 다시 열고 촬영하세요.");
        };
        let values = js_sys::Array::from(&data);
        let w = values.get(0).as_f64().unwrap_or_default();
        let h = values.get(1).as_f64().unwrap_or_default();
        let scan = photo::detect(
            &js_sys::Uint8Array::new(&values.get(2)).to_vec(),
            w as usize,
            h as usize,
        );
        let Some([x, y, cw, ch]) = scan.crop else {
            return retry(
                "테두리를 구분하지 못했습니다. 어두운 바닥과 영수증의 네 모서리가 모두 보이도록 맞춰 주세요.",
            );
        };
        if !scan.clear {
            return retry(
                "글씨가 흐리거나 빛에 가려졌습니다. 초점을 맞추고 그림자와 반사광을 피하세요.",
            );
        }
        PANEL.with_borrow_mut(|p| {
            if let Some(s) = &mut p.camera {
                s.sample = sample;
                s.crop = Some([x as f64 / w, y as f64 / h, cw as f64 / w, ch as f64 / h]);
            }
        });
        preview();
    });
}
const PHOTO: &str = r#"<div class="cam-photo"><canvas id="cam-preview" aria-label="촬영한 영수증"></canvas></div>
    <button id="cam-toggle"></button>"#;
fn draw(toggle: bool) {
    let Some((original, [x, y, w, h])) = PANEL.with_borrow_mut(|p| {
        let s = p.camera.as_mut()?;
        if toggle {
            s.original = !s.original;
        }
        Some((s.original, s.crop?))
    }) else {
        return;
    };
    if original {
        draw_photo(0., 0., 1., 1.);
        label("cam-toggle", "테두리 자른 화면 보기");
    } else {
        draw_photo(x, y, w, h);
        label("cam-toggle", "촬영 원본 보기");
    }
}
fn preview() {
    page(
        "촬영본 확인",
        format!(
            r#"{PHOTO}<p>여백만 자동으로 잘랐습니다. 금액과 글씨가 모두 보이는지 확인하세요.</p>
    <button class="primary" id="cam-use">이 사진 사용</button><button id="cam-retake">다시 찍기</button>"#
        ),
    );
    draw(false);
}
fn list() {
    if demo() {
        return page(
            "지출 선택",
            r#"<span class="cam-step">체험 모드 · 가상 지출</span>
        <button id="cam-demo">전시 준비용 문구 구입 · 12,000원</button>
        <button id="cam-back">촬영본으로 돌아가기</button>"#,
        );
    }
    let Some(term) = term() else { return };
    let seq = SEQ.get();
    page(
        "지출 선택",
        r#"<p>본인이 올려 승인된 지출을 조회합니다.</p><button id="cam-reload">다시 조회</button><button id="cam-back">촬영본으로 돌아가기</button>"#,
    );
    busy(true);
    spawn_local(async move {
        let Some(data) = call(term, seq, json!({"action":"expenses"})).await else {
            return;
        };
        busy(false);
        let choices = photo::choices(&data);
        let mut html = if choices.is_empty() {
            "<p>본인이 올려 승인된 지출이 없습니다.</p>".into()
        } else {
            String::from("<p>영수증을 등록할 지출을 선택하세요.</p>")
        };
        for (i, c) in choices.iter().enumerate() {
            html += &c.button(i);
        }
        PANEL.with_borrow_mut(|p| {
            if let Some(s) = &mut p.camera {
                s.choices = choices;
            }
        });
        html += r#"<button id="cam-reload">다시 조회</button><button id="cam-back">촬영본으로 돌아가기</button>"#;
        page("지출 선택", html);
    });
}
fn pick(id: ExpenseId) {
    let Some(term) = term() else { return };
    let seq = SEQ.get();
    page(
        "정산 확인",
        r#"<p>정산 상태와 등록 권한을 확인합니다.</p><button id="cam-reload">지출 다시 선택</button><button id="cam-back">촬영본으로 돌아가기</button>"#,
    );
    busy(true);
    spawn_local(async move {
        let Some(data) = call(
            term,
            seq,
            json!({"action":"evidence","evidence":{"op":"expense","expense_id":id}}),
        )
        .await
        else {
            return;
        };
        busy(false);
        if !photo::editable(&data, id) {
            return error("이 지출에는 등록할 수 없습니다. 정산 상태와 작성자를 확인하세요.");
        }
        let title = plain(data["title"].as_str().unwrap_or_default());
        let Ok(s) = serde_json::from_value::<Settlement>(data) else {
            return error("정산 내역을 확인하지 못했습니다.");
        };
        PANEL.with_borrow_mut(|p| p.settlement = Some(s));
        review(&title);
    });
}
fn review(title: &str) {
    let (action, back) = if demo() {
        ("등록 연습 마치기", "")
    } else {
        (
            "촬영 원본 등록",
            r#"<button id="cam-settlement">정산 내역 보기 · 촬영본 지우기</button>"#,
        )
    };
    page(
        "증빙 등록",
        format!(
            r#"<h3>{title}</h3>{PHOTO}
        <p id="rc-ocr">원본을 보고 사용일, 상호와 금액을 직접 입력하세요.</p>
        {REVIEW_FIELDS}
        <button class="primary" id="rc-upload">{action}</button>
        <button id="cam-reload">지출 다시 선택</button><button id="cam-retake">다시 찍기</button>{back}"#
        ),
    );
    draw(false);
    if demo() && PANEL.with_borrow(|p| p.camera.as_ref().is_some_and(|s| s.sample)) {
        for (id, value) in FIELDS
            .into_iter()
            .zip(["2026-12-19", "학생회 문구점", "12000"])
        {
            input(id).set_value(value);
        }
        label(
            "rc-ocr",
            "체험용 예시입니다. 세 항목을 영수증과 대조하세요.",
        );
    }
}
pub(super) fn submit(mut body: Value) {
    if demo() {
        reset();
        return page(
            "등록 연습 완료",
            r#"<div class="cam-result"><small>모의 증빙 번호</small><strong>체험-0001</strong><p>실제 등록이나 전송은 이루어지지 않았습니다. 실제 등록 후에는 종이 원본에 발급된 번호를 적어 총무부에 제출하세요.</p></div>"#,
        );
    }
    let Some(id) = expense() else { return };
    if connection::offline() {
        return error("연결을 복구한 뒤 다시 등록하세요.");
    }
    let seq = SEQ.get();
    busy(true);
    spawn_local(async move {
        let bytes = source_bytes().await;
        if !current(seq) {
            return;
        }
        let raw = bytes
            .map(|v| js_sys::Uint8Array::new(&v).to_vec())
            .unwrap_or_default();
        let name = if raw.starts_with(b"\xff\xd8\xff") {
            "receipt.jpg"
        } else if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            "receipt.png"
        } else {
            busy(false);
            return error("원본을 읽지 못했습니다. 다시 촬영하세요.");
        };
        body["file"] = json!({"name":name,"data":data_encoding::BASE64.encode(&raw)});
        busy(false);
        write(json!({"op":"upload","expense_id":id}), body, "");
    });
}
pub(super) fn success(data: &Value) {
    clear();
    PANEL.with_borrow_mut(|p| {
        p.busy = false;
        p.dirty = true;
        p.retry = None;
        p.camera = None;
    });
    if let Some(result) = photo::registered(data) {
        page("증빙 등록 완료", result);
    } else {
        page(
            "등록 결과 확인",
            r#"<p>증빙 번호를 읽지 못했습니다. 다시 등록하기 전에 정산 내역을 확인하세요.</p><button id="cam-settlement">정산 내역 보기</button>"#,
        );
    }
}

pub(super) fn handle(id: &str) -> bool {
    if matches!(id, "m-camera" | "rc-add") {
        if !VIEW.with_borrow(|v| v.as_ref().is_some_and(|v| v.can_capture())) {
            page("영수증 촬영", "<p>이 계정은 증빙을 등록할 수 없습니다.</p>");
        } else if connection::offline() && !demo() {
            page("영수증 촬영", "<p>서버에 연결한 후 촬영하세요.</p>");
        } else {
            if id == "m-camera" {
                reset();
            }
            start(expense());
        }
        return true;
    }
    if id == "cam-settlement" {
        if let Some(id) = expense() {
            let dirty = PANEL.with_borrow(|p| p.dirty);
            reset();
            PANEL.with_borrow_mut(|p| p.dirty = dirty);
            read(Some(id), "");
        }
        return true;
    }
    if !id.starts_with("cam-") || !active() {
        return false;
    }
    let preset = PANEL.with_borrow(|p| p.camera.as_ref()?.preset);
    match id {
        "cam-open" => open(),
        "cam-file" if preset.is_some() => {
            clear();
            PANEL.with_borrow_mut(|p| p.camera = None);
            show("영수증 추가", upload_form());
        }
        "cam-sample" if demo() => shoot(true),
        "cam-shoot" => shoot(false),
        "cam-retake" => start(preset),
        "cam-toggle" => draw(true),
        "cam-back" => preview(),
        "cam-use" => {
            if let Some(id) = preset {
                pick(id)
            } else {
                list()
            }
        }
        "cam-reload" => list(),
        "cam-demo" if demo() => review("전시 준비용 문구 구입 · 체험용"),
        _ => {
            if let Some(index) = id
                .strip_prefix("cam-pick-")
                .and_then(|s| s.parse::<usize>().ok())
                && let Some(id) =
                    PANEL.with_borrow(|p| Some(p.camera.as_ref()?.choices.get(index)?.id))
            {
                pick(id)
            }
        }
    }
    true
}
