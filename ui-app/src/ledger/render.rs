use super::*;
use std::collections::BTreeMap;

fn options(items: BTreeMap<String, String>, selected: &str) -> String {
    let mut entries: Vec<_> = items.into_iter().collect();
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    let mut html = String::new();
    for (id, name) in entries {
        html += &format!(
            r#"<option value="{}" {}>{}</option>"#,
            plain(&id),
            if id == selected { "selected" } else { "" },
            plain(&name)
        )
    }
    html
}
fn cell(value: i128) -> String {
    if value == 0 {
        "–".into()
    } else {
        grouped(value)
    }
}
impl Desk {
    pub fn main(&self, term: &str) -> String {
        let mut html = format!(
            r#"<section id="lg"><header class="row"><div><small>{term} · 전체 부서</small><h1>장부</h1></div>
            <div class="budget-actions"><button id="lg-budget">예산</button><button id="op-open">장부 개시</button><button id="bk-open">통장 대조</button><button id="lg-refresh">새로고침</button>
            <button id="lg-verify">무결성 검사</button><button class="primary" id="lg-export">내보내기</button></div></header>
            <div id="lg-proof" role="status">{}</div>"#,
            self.proof_html()
        );
        let Some(book) = &self.book else {
            return html + &empty(self.error.unwrap_or("장부를 불러오는 중입니다.")) + "</section>";
        };
        if !book.opened {
            html += r#"<p class="budget-notice">장부 개시 전입니다. 총무부장이 기초 잔액과 이전 장부를 확인해 공동 결재를 요청하세요.</p>"#;
        }
        let depts = book
            .rows
            .iter()
            .filter_map(|r| Some((r.department_id?.to_string(), r.department.clone()?)))
            .collect();
        let lines = book
            .rows
            .iter()
            .filter_map(|r| {
                Some((
                    r.line_id?.to_string(),
                    format!("{} · {}", r.department.as_ref()?, r.item()),
                ))
            })
            .collect();
        let f = &self.filter;
        html += &format!(
            r#"<div class="glass lg-filters">
            <label>시작일<input id="lg-start" type="date" max="9999-12-31" value="{}"></label>
            <label>종료일<input id="lg-end" type="date" max="9999-12-31" value="{}"></label>
            <label>부서<select id="lg-dept"><option value="">전체 부서</option>{}</select></label>
            <label>예산 항목<select id="lg-line"><option value="">전체 항목</option>{}</select></label>
            <label>최소 금액(원)<input id="lg-min" inputmode="numeric" maxlength="30" placeholder="0" value="{}"></label>
            <label>최대 금액(원)<input id="lg-max" inputmode="numeric" maxlength="30" placeholder="제한 없음" value="{}"></label>
            <div class="lg-query"><label>검색<input id="lg-query" type="search" maxlength="160" value="{}" placeholder="증빙 번호, 적요, 서류"></label>
            <button id="lg-reset">초기화</button></div></div>
            <div id="lg-results">{}</div></section>"#,
            plain(&f.start),
            plain(&f.end),
            options(depts, &f.department),
            options(lines, &f.line),
            plain(&f.min),
            plain(&f.max),
            plain(&f.query),
            self.results()
        );
        html
    }
    pub fn proof_html(&self) -> String {
        if self.checking {
            return "<p>전체 장부의 해시 사슬과 마감 봉인본을 확인하고 있습니다.</p>".into();
        }
        match &self.proof {
            Some(Proof::Valid { count, seals }) => format!(
                r#"<p class="lg-valid">정상 ({}건)　·　전체 임기 해시 사슬 및 마감 봉인본 {seals}건 확인</p>"#,
                grouped(i128::from(*count))
            ),
            Some(Proof::Mismatch { first }) => format!(
                r#"<p class="lg-invalid">{}번 기록부터 불일치　·　보관한 봉인본과 원본을 대조하세요.</p>"#,
                first
            ),
            None => String::new(),
        }
    }
    pub fn results(&self) -> String {
        let mut html = String::new();
        if let Some(note) = self.notice {
            html += &format!(r#"<p class="budget-notice" role="status">{note}</p>"#)
        }
        if let Some(error) = self.error {
            html += &format!(r#"<p role="alert" class="lg-invalid">{error}</p>"#)
        }
        let rows = match self.filtered() {
            Ok(rows) => rows,
            Err(e) => return html + &format!(r#"<p role="alert" class="lg-invalid">{e}</p>"#),
        };
        let count = rows.len();
        let income = rows.iter().map(|r| r.income).sum();
        let expense = rows.iter().map(|r| r.expense).sum();
        html += &format!(
            r#"<div class="row lg-summary"><span>조회 결과 <b>{count}건</b></span>
            <span>수입 <b class="lg-green">{}원</b></span><span>지출 <b>{}원</b></span></div>"#,
            grouped(income),
            grouped(expense)
        );
        if count == 0 {
            return html
                + &empty(if self.book.as_ref().is_some_and(|b| b.rows.is_empty()) {
                    "이 임기에 확정된 전표가 없습니다."
                } else {
                    "조건에 맞는 전표가 없습니다."
                });
        }
        html += r#"<div class="lg-scroll glass"><table aria-label="회계 장부"><thead><tr>
            <th>날짜</th><th>증빙 번호</th><th>적요</th><th>예산 항목</th><th>수입</th><th>지출</th><th>잔액</th><th>연결 서류</th>
            </tr></thead><tbody>"#;
        for r in rows.iter().skip(self.page * PAGE).take(PAGE) {
            let id = r.id;
            let selected = self.selected == Some(id);
            let mut numbers = r
                .numbers
                .first()
                .map(|n| plain(n))
                .unwrap_or_else(|| "–".into());
            if r.numbers.len() > 1 {
                numbers += &format!("<small>외 {}건</small>", r.numbers.len() - 1)
            }
            let label = if r.flag().is_empty() {
                String::new()
            } else {
                format!(r#"<small class="lg-state">{}</small>"#, r.flag())
            };
            let related=r.related().map(|(other,seq,_)|format!(r#"<button id="lg-link-{id}" data-entry="{other}" class="lg-jump">↗ {}번</button>"#,plain(seq))).unwrap_or_default();
            let doc = if r.title.is_some() {
                format!(
                    r#"<button class="lg-doc-link" id="lg-docrow-{id}" title="{}">{} ↗</button>"#,
                    plain(&r.document()),
                    if r.line_id.is_some() {
                        "결의서"
                    } else {
                        "개시 요청서"
                    }
                )
            } else {
                "–".into()
            };
            html += &format!(
                r#"<tr data-entry="{id}" aria-selected="{selected}"><td>{}<small>#{} {related}</small></td>
                <td>{numbers}</td><td><button class="lg-description" id="lg-row-{id}">{}</button>{label}</td>
                <td>{}<small>{}</small></td><td class="lg-green">{}</td><td>{}</td><td>{}</td><td>{doc}</td></tr>"#,
                plain(&r.date),
                plain(&r.seq),
                plain(&r.description),
                plain(r.line.as_deref().unwrap_or("–")),
                plain(r.department.as_deref().unwrap_or_default()),
                cell(r.income),
                cell(r.expense),
                grouped(r.balance)
            )
        }
        html += r#"</tbody></table></div><small class="lg-note">단위 원 · 잔액은 해당 거래까지 전체 수입에서 지출을 뺀 값입니다. 정정 금액은 음수로 표시합니다.</small>"#;
        if count > PAGE {
            let pages = count.div_ceil(PAGE);
            html += &format!(
                r#"<footer class="row"><button id="lg-prev" {}>이전</button><span>{} / {pages}</span><button id="lg-next" {}>다음</button></footer>"#,
                if self.page == 0 { "disabled" } else { "" },
                self.page + 1,
                if self.page + 1 >= pages {
                    "disabled"
                } else {
                    ""
                }
            )
        }
        html
    }
    pub fn panel(&self) -> String {
        let Some(row) = self.selected_row() else {
            return empty("장부에서 전표를 선택하세요.");
        };
        let Some(d) = self.detail.as_ref().filter(|d| d.id == row.id) else {
            return empty(self.error.unwrap_or("전표를 확인하는 중입니다."));
        };
        let mut html = format!(
            r#"<section id="lg-detail"><small>{} · {}번 전표</small><h3>{}</h3>
            <small>기장　{} · {}</small>"#,
            plain(&row.date),
            plain(&row.seq),
            plain(&row.description),
            plain(&d.created_by),
            plain(&d.created_at)
        );
        if let Some((id, seq, kind)) = row.related() {
            html += &format!(
                r#"<button id="lg-related-{id}" class="lg-related">{kind} {}번 보기 ↗</button>"#,
                plain(seq)
            )
        }
        html += r#"<table><thead><tr><th>계정</th><th>차변</th><th>대변</th></tr></thead><tbody>"#;
        for l in &d.lines {
            html += &format!(
                r#"<tr><td title="{}">{}</td><td>{}</td><td>{}</td></tr>"#,
                plain(&l.code),
                plain(&l.name),
                cell(l.debit),
                cell(l.credit)
            )
        }
        html += "</tbody></table>";
        if !d.documents.is_empty() {
            html += "<h4>연결 서류와 승인 기록</h4>"
        }
        for (i, doc) in d.documents.iter().enumerate() {
            html += &format!(
                r#"<button id="lg-paper-{i}" class="lg-paper">{} · v{} ↗</button>"#,
                plain(&doc.title),
                doc.number
            );
            for step in &doc.steps {
                let role = if step.kind == "President" {
                    "학회장"
                } else {
                    "부학회장"
                };
                let proxy = if step.delegated { " 대행" } else { "" };
                html += &format!(
                    r#"<div class="lg-vote"><span>{role}{proxy} · {}</span><b>승인</b><small>{}</small></div>"#,
                    plain(&step.name),
                    plain(&step.at)
                )
            }
        }
        if !d.receipts.is_empty() {
            html += "<h4>증빙</h4>"
        }
        for r in &d.receipts {
            let note = if r.lost { " · 분실 승인" } else { "" };
            let title = format!("{} · {}원{note}", plain(&r.number), grouped(r.amount));
            if let Some(id) = r.id {
                html += &format!(
                    r#"<button class="lg-paper" id="lg-receipt-{id}">{title}　원본 ↗</button>"#
                )
            } else {
                html += &format!(r#"<div>{title}<small>원본 열람 제한</small></div>"#)
            }
        }
        html += &format!(
            r#"<details class="lg-hashes"><summary>전표 해시 · SHA-256</summary><small>현재 해시</small><code>{}</code>
            <small>이전 해시</small><code>{}</code></details>"#,
            plain(&d.hash),
            plain(&d.prev_hash)
        );
        if d.can_reverse
            && row.related().is_none()
            && !matches!(self.proof, Some(Proof::Mismatch { .. }))
        {
            html += r#"<button id="lg-reverse">정정 기록 추가</button>"#
        }
        html + "</section>"
    }
    pub fn correction(&self) -> Option<String> {
        let row = self.selected_row()?;
        let today = &self.book.as_ref()?.today;
        if matches!(self.proof, Some(Proof::Mismatch { .. }))
            || !self
                .detail
                .as_ref()
                .is_some_and(|d| d.can_reverse && d.id == row.id)
            || row.related().is_some()
        {
            return None;
        }
        Some(format!(
            r#"<section class="expense"><h3>{}번 · {}</h3><p>원전표를 보존하고 같은 금액의 차변과 대변을 맞바꾼 전표를 추가합니다. 확정 후에는 다시 정정할 수 없습니다.</p>
            <div class="expense-band">정정 금액 <strong>{}원</strong></div>
            <label>정정일<input id="lg-date" type="date" min="{}" max="{}" value="{}"></label>
            <small>원전표의 달이 마감됐다면 이후 마감되지 않은 달의 날짜를 선택하세요.</small>
            <label>정정 사유<input id="lg-reason" maxlength="500" placeholder="예시) 주문 취소로 전액 환불"></label>
            <p id="lg-warning" role="alert" hidden></p><footer><button id="lg-cancel">취소</button><button class="primary" id="lg-confirm">정정 기록 확정</button></footer></section>"#,
            plain(&row.seq),
            plain(&row.description),
            grouped(row.income.abs().max(row.expense.abs())),
            plain(&row.date),
            plain(today),
            plain(today)
        ))
    }
}
