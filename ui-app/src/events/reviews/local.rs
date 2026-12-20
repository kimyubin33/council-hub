use super::*;
use crate::meeting::{esc, raw, rows};

fn error(msg: &str) {
    desk(|d, _| {
        d.busy = false;
        d.error = msg.into();
    });
    status()
}
fn term() -> Option<TermId> {
    desk(|_, w| w.profile.member.term_id)
}
async fn call(t: TermId, r: Value) -> Result<Value, String> {
    api::call("local_drafts", json!({"termId":t,"request":r})).await
}
fn result(v: &Value) {
    connection::count(rows(&v["items"]).len());
}

pub(super) fn save() {
    let Some(t) = term() else {
        return;
    };
    let Some((key, kind, draft, id, revision)) = desk(|d, _| {
        let e = d.editor.as_ref()?;
        let key = e.local.clone().or_else(request_key)?;
        Some((key, e.kind.clone(), e.draft.clone(), e.id, e.revision))
    })
    .flatten() else {
        return;
    };
    if !draft.files.is_empty() || !KINDS.iter().any(|(k, _)| *k == kind) {
        error("이 서류는 온라인에서만 저장할 수 있습니다.");
        return;
    }
    let pending = desk(|d, _| {
        d.busy = true;
        d.retry
            .clone()
            .filter(|r| matches!(r["action"].as_str(), Some("create" | "edit")))
    })
    .flatten();
    let seq = invalidate();
    status();
    spawn_local(async move {
        let res = call(
            t,
            json!({"action":"save","key":key,"kind":kind,"id":id,"revision":revision,
            "department_id":draft.department_id,"title":draft.title,"body":draft.body,"pending":pending}),
        )
        .await;
        if REQUEST.get() != seq || term() != Some(t) {
            return;
        }
        match res {
            Ok(v) => {
                result(&v);
                desk(|d, _| {
                    d.busy = false;
                    d.error.clear();
                    d.message = if d.retry.is_some() {
                        "서버의 저장 응답을 받지 못했습니다. 연결 후 ‘서버에 초안 저장’을 누르면 같은 요청으로 다시 확인합니다.".into()
                    } else {
                        "이 기기에만 저장했습니다. 로그아웃·임기 변경·앱 종료 전에 서버에 저장하세요.".into()
                    };
                    if let Some(e) = &mut d.editor {
                        e.local = Some(key);
                        e.saved = draft;
                        e.saved_at = Some(now());
                        e.checked = false;
                    }
                });
                status();
            }
            Err(e) if e == "SESSION_EXPIRED" || e == "ACCESS_REVOKED" => expired(),
            Err(e) if e == "LOCAL_LIMIT" => {
                error("기기 초안은 최대 20건입니다. 이전 초안을 정리하세요.")
            }
            _ => error("기기에 저장하지 못했습니다. 화면을 닫지 말고 다시 시도하세요."),
        }
    });
}
pub(super) fn delete_after_save(key: String) {
    let Some(t) = term() else {
        return;
    };
    spawn_local(async move {
        let res = call(t, json!({"action":"delete","key":key})).await;
        if term() == Some(t)
            && let Ok(v) = res
        {
            result(&v);
        }
    });
}

fn show(v: &Value) {
    result(v);
    let mut body = String::from(
        r#"<div class="hb-dialog"><p>이 로그인 세션에서만 열 수 있습니다. 로그아웃, 임기 변경 또는 앱 종료 전에 서버에 저장하세요.</p>"#,
    );
    if rows(&v["items"]).is_empty() {
        body += "<h3>기기에 저장한 초안이 없습니다.</h3>";
    }
    for item in rows(&v["items"]) {
        let key = esc(&item["local_id"]);
        let mut title = esc(&item["draft"]["title"]);
        if title.trim().is_empty() {
            title = "제목 없는 초안".into();
        }
        let at = crate::reviews::date(item["saved_at"].as_u64().unwrap_or(0));
        let kind = KINDS
            .iter()
            .find(|(k, _)| *k == raw(&item["kind"]))
            .map_or("서류", |x| x.1);
        body += &format!(
            r#"<div class="row"><button class="item" id="review-device-open-{key}"><span class="item-text"><b>{title}</b><small>{kind} · 기기 저장 {at}</small></span></button><button id="review-device-remove-{key}">삭제</button></div>"#
        );
    }
    popup("기기 초안", body + "</div>");
}
fn restore(v: &Value, key: &str) {
    let Some(r) = rows(&v["items"]).iter().find(|r| r["local_id"] == key) else {
        show(v);
        return;
    };
    let mut draft = r["draft"].clone();
    draft["files"] = json!([]);
    let (Ok(draft), Ok(id)) = (
        serde_json::from_value::<Draft>(draft),
        serde_json::from_value::<Option<DocumentId>>(r["id"].clone()),
    ) else {
        return;
    };
    let e = Editor {
        draft: draft.clone(),
        saved: draft,
        local: Some(key.to_owned()),
        id,
        kind: raw(&r["kind"]).to_owned(),
        revision: r["revision"].as_i64().unwrap_or_default(),
        saved_at: r["saved_at"].as_u64(),
        ..Default::default()
    };
    dialog().close();
    desk(|d, _| {
        *d = Desk {
            editor: Some(e),
            retry: r["pending"].is_object().then(|| r["pending"].clone()),
            tab: 4,
            message: "기기 초안입니다. 연결 후 내용을 확인하고 서버에 저장하세요.".into(),
            ..Default::default()
        }
    });
    refresh(Some(true));
    status();
}
pub(super) fn open(action: &str) {
    let Some(t) = term() else {
        return;
    };
    if let Some(key) = action.strip_prefix("remove-") {
        popup(
            "기기 초안을 삭제할까요?",
            format!(
                r#"<p>기기에만 저장한 내용은 복구할 수 없습니다.</p><button id="review-device-list">취소</button> <button id="review-device-delete-{key}">삭제</button>"#
            ),
        );
        return;
    }
    let id = action.strip_prefix("open-").map(str::to_owned);
    let request = match action.strip_prefix("delete-") {
        Some(key) => json!({"action":"delete","key":key}),
        None => json!({"action":"list"}),
    };
    popup(
        "기기 초안",
        r#"<p id="device-loading">저장한 내용을 확인하고 있습니다…</p>"#.into(),
    );
    let seq = invalidate();
    spawn_local(async move {
        let res = call(t, request).await;
        if seq != REQUEST.get()
            || !dialog().open()
            || document().get_element_by_id("device-loading").is_none()
        {
            return;
        }
        match res {
            Ok(v) => {
                if let Some(key) = id {
                    restore(&v, &key)
                } else {
                    show(&v)
                }
            }
            Err(e) if e == "SESSION_EXPIRED" || e == "ACCESS_REVOKED" => expired(),
            _ => label("device-loading", "기기 초안을 읽지 못했습니다."),
        }
    })
}
