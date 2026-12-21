use super::*;
use crate::view::{empty, icon, plain};
use core_approval::{Review, Step};
use core_types::{RoomKind, workspace::Workspace};
use pulldown_cmark::{Event, Parser, Tag, TagEnd, html};

// Raw HTML is displayed literally. Keep link and image labels, never navigate
// away from the desktop app or load a remote resource from a document.
pub fn markdown(src: &str) -> String {
    render_markdown(Parser::new(src))
}
pub fn markdown_table(src: &str) -> String {
    render_markdown(Parser::new_ext(src, pulldown_cmark::Options::ENABLE_TABLES))
}
fn render_markdown(parser: Parser<'_>) -> String {
    let mut out = String::new();
    let safe = parser.filter_map(|event| match event {
        Event::Html(s) | Event::InlineHtml(s) => Some(Event::Text(s)),
        Event::Start(Tag::Link { .. } | Tag::Image { .. })
        | Event::End(TagEnd::Link | TagEnd::Image) => None,
        e => Some(e),
    });
    html::push_html(&mut out, safe);
    out
}

pub(crate) fn date(seconds: u64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(seconds as i64) else {
        return String::new();
    };
    let t = t.to_offset(time::UtcOffset::from_hms(9, 0, 0).unwrap_or(time::UtcOffset::UTC));
    format!(
        "{:02}.{:02} {:02}:{:02}",
        t.month() as u8,
        t.day(),
        t.hour(),
        t.minute()
    )
}

fn kind(key: &str) -> &'static str {
    if key == "opening" {
        return "장부 개시";
    }
    if key == "closing" {
        return "월 마감";
    }
    if key == "loss" {
        return "원본 분실 사유서";
    }
    if key == "supplement" {
        return "초과 지출 추가 결재";
    }
    if key == "expense" {
        return "지출 결의서";
    }
    if key == "budget" {
        return "예산안";
    }
    if key == "settings" {
        return "설정 변경";
    }
    KINDS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or("서류", |(_, label)| label)
}
fn role(k: ApproverKind) -> &'static str {
    match k {
        ApproverKind::President => "학회장",
        ApproverKind::VicePresident => "부학회장",
        ApproverKind::DeptLead => "담당 부장",
        ApproverKind::Delegate => "대행",
    }
}
fn decision(d: ApprovalDecision) -> (&'static str, &'static str) {
    match d {
        ApprovalDecision::Pending => ("wait", "대기"),
        ApprovalDecision::Approved => ("yes", "승인"),
        ApprovalDecision::Rejected => ("no", "반려"),
    }
}
fn status(s: DocumentStatus) -> &'static str {
    match s {
        DocumentStatus::InReview => r#"<span class="tag blue">검토 중</span>"#,
        DocumentStatus::Approved => r#"<span class="tag green">통과</span>"#,
        DocumentStatus::Rejected => r#"<span class="tag no">반려</span>"#,
        DocumentStatus::Draft => r#"<span class="tag gold">작성 중</span>"#,
    }
}
fn dept(space: &Workspace, id: DepartmentId) -> String {
    space
        .rooms
        .iter()
        .find(|r| r.department_id == Some(id))
        .map_or_else(|| "담당 부서".into(), |r| plain(&r.name))
}
pub fn department_options(
    space: &Workspace,
    selected: Option<DepartmentId>,
    exclude: bool,
) -> String {
    space
        .rooms
        .iter()
        .filter(|r| r.kind == RoomKind::Department)
        .filter_map(|r| {
            let id = r.department_id?;
            if exclude && Some(id) == selected {
                return None;
            }
            let sel = if Some(id) == selected { "selected" } else { "" };
            Some(format!(
                r#"<option value="{id}" {sel}>{}</option>"#,
                plain(&r.name)
            ))
        })
        .collect()
}
impl Item {
    fn row(&self, i: usize) -> String {
        let title = if self.title.trim().is_empty() {
            "제목 없는 서류".into()
        } else {
            plain(&self.title)
        };
        let mut version = self.number.map_or(String::new(), |n| format!(" · v{n}"));
        if let Some(amount) = self
            .expense_amount
            .as_ref()
            .and_then(|s| s.parse::<core_types::Money>().ok())
        {
            version += &format!(" · {amount}");
        }
        let mut steps = String::new();
        if let (Some(kinds), Some(ds)) = (self.positions, self.decisions) {
            for (k, d) in kinds.into_iter().zip(ds) {
                let (style, label) = decision(d);
                steps += &format!(
                    r#"<span class="step-dot {style}" title="{} {label}"><i></i>{}<span class="sr-only">{label}</span></span>"#,
                    role(k),
                    role(k)
                );
            }
        }
        let extra = if self.delegation_id.is_some() {
            " · 대행"
        } else {
            ""
        };
        format!(
            r#"<button class="doc-row" id="review-open-{i}"><span class="tile">{}</span>
            <span class="item-text"><b>{title}</b><small>{} · {} · {}{version}{extra}</small></span>
            <span class="doc-track">{steps}</span><time>{}</time>{}{}</button>"#,
            icon("paper"),
            kind(&self.kind),
            plain(self.department.as_deref().unwrap_or("부서 미지정")),
            plain(&self.author_name),
            self.submitted_at.map_or_else(|| "초안".into(), date),
            status(self.status),
            icon("chevron")
        )
    }
}

impl Desk {
    fn inbox(&self, space: &Workspace) -> String {
        let me = space.profile.member.user_id;
        let mut out = format!(
            r#"<header class="doc-head"><h1>결재함</h1><button id="review-refresh" class="icon" aria-label="결재함 새로고침" title="새로고침">{}</button>
            <button id="review-device-list">기기 초안</button><button class="primary" id="review-new">{}서류 작성</button></header><div class="tabs doc-tabs">"#,
            icon("refresh"),
            icon("paper")
        );
        for (i, title) in TABS.iter().enumerate() {
            let n = self.rows.iter().filter(|r| r.in_tab(i, me)).count();
            out += &format!(
                r#"<button id="review-tab-{i}" aria-pressed="{}">{title}<span>{n}</span></button>"#,
                self.tab == i
            );
        }
        out += "</div><section class=\"glass doc-list\">";
        let rows: String = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.in_tab(self.tab, me))
            .map(|(i, r)| r.row(i))
            .collect();
        if !rows.is_empty() {
            out += &rows;
        } else if self.busy {
            out += &empty("결재함을 불러오는 중입니다.");
        } else if self.error.is_empty() {
            out += &empty(
                [
                    "지금 검토할 서류가 없습니다.",
                    "진행 중인 서류가 없습니다.",
                    "통과된 서류가 없습니다.",
                    "반려된 서류가 없습니다.",
                    "저장하거나 제출한 서류가 없습니다.",
                ][self.tab],
            );
            if self.tab == 0 {
                out += r#"<button class="text-button" id="review-mine">내가 올린 것 보기</button>"#;
            }
        }
        out + "</section>"
    }
    pub fn main(&self, space: &Workspace, panel: bool) -> String {
        let mut out = String::from(r#"<div class="desk">"#);
        if self.file.is_some() || self.editor.is_some() {
            out += &format!(
                r#"<header class="doc-head"><button id="review-back" class="text-button">{}결재함</button>"#,
                icon("chevron")
            );
            if let Some(e) = &self.editor {
                out += &format!(
                    r#"<small id="review-saved" role="status">{}</small><button id="review-save">초안 저장</button>"#,
                    e.save_label(self.busy)
                );
            } else {
                out += r#"<button id="review-refresh">새로고침</button>"#;
            }
            let title = if self.editor.is_some() {
                "사전 점검"
            } else {
                "결재 현황"
            };
            if !cfg!(feature = "mobile") || self.editor.is_some() {
                out += &format!(
                    r#"<button id="review-panel" class="primary" {}>{title} {}</button>"#,
                    if panel { "hidden" } else { "" },
                    icon("panel")
                );
            }
            out += "</header>";
        }
        let hidden = |flag: bool| if flag { "hidden" } else { "" };
        out += &format!(
            r#"<div class="doc-error" role="alert" id="review-error" {}><span id="review-error-text">{}</span>
            <button id="review-retry">다시 시도</button><button id="review-reload">서버에서 다시 열기</button></div>
            <div class="doc-notice" role="status" id="review-notice" {}>{}</div>"#,
            hidden(self.error.is_empty()),
            plain(&self.error),
            hidden(self.message.is_empty()),
            plain(&self.message)
        );
        if let Some(e) = &self.editor {
            out += &e.render(space, self.file.as_ref());
        } else if let Some(f) = &self.file {
            out += &f.render(space, &self.note);
            if cfg!(feature = "mobile") {
                out += &f.panel(space);
            }
        } else {
            out += &self.inbox(space);
        }
        out + "</div>"
    }
    pub fn panel(&self, space: &Workspace) -> (&'static str, String) {
        if let Some(e) = &self.editor {
            return ("사전 점검", e.checks(self.busy));
        }
        if let Some(f) = &self.file {
            return ("결재 현황", f.panel(space));
        }
        ("결재 안내","<p>내 차례에서 직접 처리할 수 있는 서류를 확인하세요. 초안과 반려된 서류는 내가 올린 것에서 다시 열 수 있습니다.</p>".into())
    }
}

impl Editor {
    pub fn save_label(&self, busy: bool) -> String {
        if busy {
            "저장 상태 확인 중…".into()
        } else if self.dirty() {
            "저장할 변경 사항이 있습니다".into()
        } else if self.local.is_some() {
            "이 기기에만 저장됨".into()
        } else if let Some(t) = self.saved_at {
            format!("저장됨 {}", date(t))
        } else if self.id.is_some() {
            "저장된 초안".into()
        } else {
            "5초마다 자동 저장".into()
        }
    }
    fn render(&self, space: &Workspace, file: Option<&File>) -> String {
        let draft = &self.draft;
        let depts = department_options(space, draft.department_id, false);
        let mut prev = String::new();
        if let Some(f) = file
            && let Some(v) = f.versions.last()
        {
            prev += &format!(
                r#"<details class="history" open><summary>v{} 반려 사유</summary>{}</details>"#,
                v.number,
                f.reasons(&v.review)
            );
        }
        let hidden = if self.preview { "hidden" } else { "" };
        let show = if self.preview { "" } else { "hidden" };
        let preview = if self.preview {
            markdown(&draft.body)
        } else {
            String::new()
        };
        format!(
            r#"<div class="doc-title"><h1>서류 작성</h1><span class="tag">{}</span></div>
        {prev}<section class="glass card paper-form"><div class="doc-fields">
        <label>제목<input id="review-title" value="{}" placeholder="서류 제목" maxlength="200" autocomplete="off"></label>
        <label>담당 부서<select id="review-department"><option disabled value="" {}>부서 선택</option>{depts}</select></label></div>
        <div class="row"><label for="review-body">본문 <small>Markdown</small></label>
        <div class="doc-switch"><button id="review-write" aria-pressed="{}">작성</button><button id="review-preview" aria-pressed="{}">미리보기</button></div></div>
        <textarea id="review-body" maxlength="20000" placeholder="목적, 일정과 필요한 내용을 작성하세요." {hidden}>
{}</textarea>
        <article class="prose preview" id="review-output" {show}>{preview}</article>
        <small class="doc-length" id="review-length">{} / 20,000자</small></section>"#,
            kind(&self.kind),
            plain(&draft.title),
            if draft.department_id.is_none() {
                "selected"
            } else {
                ""
            },
            !self.preview,
            self.preview,
            plain(&draft.body),
            draft.body.chars().count()
        )
    }
    pub fn checks(&self, busy: bool) -> String {
        let mut out = String::from(
            r#"<div class="doc-checks"><section class="pc-rules" aria-label="규칙 검사"><h3>규칙 검사 <small>제출 기준</small></h3>"#,
        );
        for (label, ok) in self
            .fields()
            .into_iter()
            .chain([("서버 점검", self.ready())])
        {
            let (state, text) = if ok {
                ("yes", "완료")
            } else if label == "서버 점검" {
                (
                    "wait",
                    if self.local.is_some() {
                        "서버 저장 필요"
                    } else if busy {
                        "확인 중"
                    } else {
                        "점검 전"
                    },
                )
            } else {
                ("no", "입력 확인")
            };
            out += &format!(
                r#"<div class="check-line"><span>{label}</span><span class="step-dot {state}"><i></i>{text}</span></div>"#
            );
        }
        let disabled = |v| if v { "disabled" } else { "" };
        out += &format!(
            r#"<button id="review-check" {}>사전 점검</button></section>
            <p>제출하면 모든 부서에서 본문을 읽을 수 있습니다. AI 의견은 제출되지 않습니다.</p>
            <button id="review-send" class="primary" {}>제출</button>
            {}</div>"#,
            disabled(busy || self.local.is_some() || !self.complete()),
            disabled(busy || !self.ready()),
            crate::precheck::slot(false, self.subject().is_some())
        );
        out
    }
}

impl File {
    fn name(&self, user: UserId) -> String {
        self.names
            .get(&user)
            .map_or_else(|| "구성원".into(), |n| plain(n))
    }
    fn reasons(&self, r: &Review) -> String {
        r.steps
            .iter()
            .filter_map(|s| {
                s.reason.as_ref().map(|reason| {
                    format!(
                        r#"<div class="rejection"><b>{} 반려</b><p>{}</p></div>"#,
                        role(s.kind),
                        plain(reason)
                    )
                })
            })
            .collect()
    }
    fn step(&self, s: &Step, closed: bool) -> String {
        let (style, mut state) = decision(s.decision);
        if closed && s.decision == ApprovalDecision::Pending {
            state = "검토 종료";
        }
        let signer = s.reviewer.map_or_else(String::new, |u| {
            let who = if s.delegation.is_some() {
                "총무부장 대행 · "
            } else {
                ""
            };
            format!(
                "<small>{who}{} · {}</small>",
                self.name(u),
                date(s.decided_at.unwrap_or_default())
            )
        });
        format!(
            r#"<div class="sign"><div><b>{}</b><span class="step-dot {style}"><i></i>{state}</span></div>{signer}</div>"#,
            role(s.kind)
        )
    }
    fn past(&self, space: &Workspace, r: &Review) -> String {
        let by = r
            .corrected_by
            .map(|u| format!(" · {} 교정", self.name(u)))
            .unwrap_or_default();
        format!(
            r#"<div class="past"><small>{} · 검토 {}회차{by}</small>{}{}{}</div>"#,
            dept(space, r.department_id),
            r.target.round,
            self.step(&r.steps[0], true),
            self.step(&r.steps[1], true),
            self.reasons(r)
        )
    }
    fn render(&self, space: &Workspace, note: &str) -> String {
        let Some(v) = self.versions.last() else {
            return empty("제출본이 없습니다.");
        };
        let item = &self.item;
        let mut out = format!(
            r#"<article class="glass card doc-sheet"><div class="doc-title"><span class="tag">{} · v{}</span>{}</div>
            <h1>{}</h1><div class="doc-attribution">{} · {} · {} 제출</div><section class="prose">{}</section>{}</article>"#,
            kind(&item.kind),
            v.number,
            status(item.status),
            plain(&v.content.title),
            plain(item.department.as_deref().unwrap_or("학생회")),
            plain(&item.author_name),
            date(item.submitted_at.unwrap_or(v.review.requested_at)),
            markdown(&v.content.body),
            self.reasons(&v.review)
        );
        if let Some(p) = &self.opening {
            out += &format!(
                r#"<section class="op-sheet">{}</section>"#,
                crate::opening::summary(p)
            );
        }
        for q in &self.quotes {
            out += &format!(
                r#"<button class="expense-quote" id="expense-quote-{}">v{} 견적서 내려받기 · {}</button>"#,
                q.version,
                q.number,
                plain(&q.name)
            );
        }
        if let Some(user) = v.review.corrected_by {
            out += &format!(
                r#"<small class="correction">{} 님이 담당 부서를 교정했습니다. 현재 {}회차</small>"#,
                self.name(user),
                v.review.target.round
            );
        }
        if !v.previous_reviews.is_empty() {
            out += r#"<details class="history"><summary>이전 검토 회차</summary>"#;
            for prev in &v.previous_reviews {
                out += &self.past(space, prev);
            }
            out += "</details>";
        }
        for pair in self.versions.windows(2).rev() {
            let (old, new) = (&pair[0], &pair[1]);
            out += &format!(
                r#"<details class="history"><summary>v{} → v{} 바뀐 부분 보기</summary>{}</details>
                <details class="history"><summary>v{} · {} · 이전 본문과 반려 사유</summary><article class="prose">{}</article>"#,
                old.number,
                new.number,
                difference(&old.content, &new.content, space),
                old.number,
                plain(&old.content.title),
                markdown(&old.content.body)
            );
            for prev in old
                .previous_reviews
                .iter()
                .chain(std::iter::once(&old.review))
            {
                out += &self.past(space, prev);
            }
            out += "</details>";
        }
        out += &format!(
            r#"<section class="glass card doc-notes"><h2>검토 의견 <span class="total">{}</span></h2>"#,
            self.comments.len()
        );
        for c in &self.comments {
            let n = self
                .versions
                .iter()
                .find(|v| v.review.target.version == c.version)
                .map_or(0, |v| v.number);
            out += &format!(
                r#"<div class="doc-comment"><small>{} · v{n} · {}회차 · {}</small><p>{}</p></div>"#,
                plain(&c.author_name),
                c.round,
                date(c.created_at),
                plain(&c.body)
            );
        }
        if item.status == DocumentStatus::InReview && !space.profile.read_only {
            out += &format!(
                r#"<div class="add-comment"><textarea id="review-note" aria-label="검토 의견" placeholder="검토 의견을 남겨 주세요." rows="2" maxlength="4000">{}</textarea><button id="review-comment">등록</button></div>"#,
                plain(note)
            );
        } else if self.comments.is_empty() {
            out += "<p>등록된 의견이 없습니다.</p>";
        }
        out + "</section>"
    }
    fn panel(&self, space: &Workspace) -> String {
        let me = space.profile.member.user_id;
        let Some(v) = self.versions.last() else {
            return String::new();
        };
        let closed = self.item.status != DocumentStatus::InReview;
        let mut out = format!(
            r#"<div class="signatures"><small>v{} · 검토 {}회차</small>{}{}"#,
            v.number,
            v.review.target.round,
            self.step(&v.review.steps[0], closed),
            self.step(&v.review.steps[1], closed)
        );
        if let Some(x) = &self.expense {
            out += &format!(
                r#"<section class="expense-impact"><small>예산 영향 · {}학기</small><h3>{}</h3><strong>결의 금액 {}</strong>"#,
                x.semester,
                plain(&x.name),
                x.amount()
            );
            if !closed {
                let before = x
                    .remaining
                    .parse::<core_types::Money>()
                    .unwrap_or(core_types::Money::ZERO);
                if x.over() {
                    out += &format!(
                        r#"<p class="expense-warn">현재 잔액 {before} · 잔액이 부족해 승인할 수 없습니다.</p>"#
                    );
                } else if let Ok(after) = x.after.parse::<core_types::Money>() {
                    out += &format!("<p>잔액 {before} → {after}</p>");
                }
            }
            out += "</section>";
        }
        if self.item.pending(me) && !space.profile.read_only {
            if self.can_correct(me)
                && !department_options(space, self.item.department_id, true).is_empty()
            {
                out += r#"<button id="review-correct" class="text-button">담당 부서 교정</button>"#;
            }
            if let Some(office) = self.item.delegate_for {
                let label = format!("{} 대행", office.label());
                if self.item.pending_as.is_some() {
                    out += &format!(
                        r#"<label>결재 자격<select id="review-as"><option value="regular">담당 부장</option><option value="delegate">{label}</option></select></label>"#
                    );
                } else {
                    out += &format!(r#"<p class="tag gold">{label}</p>"#);
                }
            }
            let disabled =
                if cfg!(feature = "mobile") || self.expense.as_ref().is_some_and(Impact::over) {
                    "disabled"
                } else {
                    ""
                };
            let note = if cfg!(feature = "mobile") {
                "<small>기기 인증을 연결하기 전까지 승인은 데스크톱에서 진행하세요.</small>"
            } else {
                ""
            };
            out += &format!(
                r#"<div class="decision-buttons">{note}<button id="review-reject">반려</button><button id="review-approve" class="primary" {disabled}>승인</button></div>"#
            );
        } else if self.item.kind == "expense"
            && self.item.author == me
            && self.item.status == DocumentStatus::Rejected
            && !space.profile.read_only
        {
            out += r#"<button class="primary" id="expense-revise">수정본 작성</button>"#;
        } else if let Some(x) = &self.expense
            && self.item.author == me
            && self.item.status == DocumentStatus::Approved
        {
            out += &format!(
                r#"<button class="primary" id="rc-expense-{}">정산하기</button>"#,
                x.id
            );
        } else if !matches!(
            self.item.kind.as_str(),
            "settings" | "budget" | "loss" | "supplement" | "closing" | "opening"
        ) && self.item.author == me
            && self.item.status == DocumentStatus::Rejected
            && !space.profile.read_only
        {
            out += r#"<p>반려 사유를 확인한 뒤 새 초안을 작성하세요.</p><button class="primary" id="review-revise">수정본 작성</button>"#;
        } else {
            out += match self.item.status {
                DocumentStatus::InReview => {
                    "<p>두 사람의 승인이 필요합니다. 현재 다른 결재자의 검토를 기다리고 있습니다.</p>"
                }
                DocumentStatus::Approved => "<p>두 사람이 모두 승인했습니다.</p>",
                _ => "<p>반려로 검토가 종료됐습니다.</p>",
            };
        }
        out + "</div>"
    }
}

// Show the changed range between the common prefix and suffix, including
// insertions and deletions. Linear time even for a 20,000-line document.
fn difference(old: &Draft, new: &Draft, space: &Workspace) -> String {
    let mut out = String::new();
    if old.title != new.title {
        out += &format!(
            "<p>제목 변경</p><del>{}</del><ins>{}</ins>",
            plain(&old.title),
            plain(&new.title)
        );
    }
    if let (Some(a), Some(b)) = (old.department_id, new.department_id)
        && a != b
    {
        out += &format!(
            "<p>담당 부서 변경</p><del>{}</del><ins>{}</ins>",
            dept(space, a),
            dept(space, b)
        );
    }
    let a: Vec<_> = old.body.lines().collect();
    let b: Vec<_> = new.body.lines().collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    if start + end < a.len() || start + end < b.len() {
        out += &format!("<p>본문 {}번째 줄부터 변경</p>", start + 1);
        if start + end < a.len() {
            out += &format!("<del>{}</del>", plain(&a[start..a.len() - end].join("\n")));
        }
        if start + end < b.len() {
            out += &format!("<ins>{}</ins>", plain(&b[start..b.len() - end].join("\n")));
        }
    }
    if out.is_empty() {
        "<p>제목과 본문, 담당 부서가 동일합니다.</p>".into()
    } else {
        out
    }
}
