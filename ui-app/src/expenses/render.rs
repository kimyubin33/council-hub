use super::*;

impl Book {
    pub fn view(&self) -> String {
        let mut html = String::from(
            r#"<section class="expense" id="expense-list"><div class="row"><small>결의서별 최신 제출본</small>"#,
        );
        if self.can_submit {
            html += r#"<button id="expense-new" class="primary">결의서 작성</button>"#;
        }
        html += "</div>";
        if self.requests.is_empty() {
            html += &empty("제출된 지출 결의서가 없습니다.");
        }
        for (i, r) in self.requests.iter().enumerate() {
            let status = match r.status.as_str() {
                "Approved" => "승인 완료",
                "Rejected" => "반려",
                _ => "검토 중",
            };
            let amount = r.amount.parse::<Money>().unwrap_or(Money::ZERO);
            html += &format!(
                r#"<article><div><b>{}</b> <small>{} · {} · {} · v{}</small></div>
                <strong>{amount}</strong><span class="tag">{status}</span>"#,
                plain(&r.title),
                plain(&r.department),
                plain(&r.line),
                plain(&r.planned_on),
                r.number
            );
            if r.mine && self.can_submit {
                if r.status == "Approved" {
                    html += &format!(
                        r#"<button id="rc-expense-{}" class="primary">정산하기</button>"#,
                        r.id
                    );
                }
                html += &format!(r#"<button id="expense-view-{i}">열기</button>"#);
                if r.revision_data.is_some() {
                    html += &format!(r#"<button id="expense-again-{i}">수정</button>"#);
                }
            }
            html += "</article>";
        }
        html + "</section>"
    }
}

impl Form {
    fn basics(&self, book: &Book) -> String {
        let reason = self
            .rejection
            .as_ref()
            .map(|s| format!(r#"<p class="expense-warn">반려 사유 · {}</p>"#, plain(s)))
            .unwrap_or_default();
        format!(
            r#"{reason}<label>제목<input id="expense-title" maxlength="200" placeholder="예시) 체육대회 생수 구입" value="{}"></label>
            <div class="expense-cols"><label>담당 부서<input readonly value="{}"></label>
            <label>사용 예정일<input type="date" id="expense-date" min="0001-01-01" max="9999-12-31" value="{}"></label></div>
            <label>사용 목적<input id="expense-purpose" maxlength="500" placeholder="사용 대상과 지출이 필요한 이유를 입력하세요." value="{}"></label>"#,
            plain(&self.title),
            plain(book.department.as_deref().unwrap_or_default()),
            plain(&self.date),
            plain(&self.purpose)
        )
    }
    fn choices(&self, book: &Book) -> String {
        let mut html = String::from(
            r#"<p>소속 부서의 예산 항목을 선택하세요. 표시된 잔액은 이미 승인된 결의금을 제외한 금액입니다.</p>"#,
        );
        if book.lines.is_empty() {
            html += &empty("확정된 예산 항목이 없습니다. 먼저 부서 예산을 편성해 주세요.");
        }
        for (i, l) in book.lines.iter().enumerate() {
            let disabled = if l.balance() == Money::ZERO {
                "disabled"
            } else {
                ""
            };
            html += &format!(
                r#"<button class="expense-line" id="expense-line-{i}" aria-pressed="{}" {disabled}>
                <span>{}학기　{}</span><b>잔액 {}</b></button>"#,
                Some(l.id) == self.selected,
                l.semester,
                plain(&l.name),
                l.balance()
            );
        }
        html
    }
    fn items(&self, book: &Book) -> String {
        let Some(line) = self.line(book) else {
            return empty("예산 항목을 다시 선택하세요.");
        };
        let mut html = format!(
            r#"<div class="expense-band"><span>{}학기 · {}</span><strong>잔액 {}</strong></div>"#,
            line.semester,
            plain(&line.name),
            line.balance()
        );
        html += r#"<div class="expense-row expense-head"><span>품목</span><span>단가(원)</span><span>수량</span><span>금액</span><span>거래처</span></div>"#;
        for (i, row) in self.rows.iter().enumerate() {
            html += &format!(
                r#"<div class="expense-row">
                <input id="expense-name-{i}" maxlength="80" aria-label="품목 {}" value="{}">
                <input id="expense-price-{i}" inputmode="numeric" maxlength="30" aria-label="단가" value="{}">
                <input id="expense-qty-{i}" inputmode="numeric" maxlength="10" aria-label="수량" value="{}">
                <output id="expense-cost-{i}">—</output>
                <input id="expense-vendor-{i}" maxlength="80" aria-label="거래처" placeholder="거래처" value="{}">
                <button class="text-button" id="expense-remove-{i}" aria-label="품목 삭제" {}>삭제</button></div>"#,
                i + 1,
                plain(&row.name),
                plain(&row.price),
                plain(&row.quantity),
                plain(&row.vendor),
                if self.rows.len() == 1 { "disabled" } else { "" }
            );
        }
        html += r#"<div class="row expense-sum"><button id="expense-add">＋ 품목 추가</button>
            <span>합계　<strong id="expense-total" aria-live="polite">—</strong></span></div>"#;
        html
    }
    fn final_step(&self, book: &Book, confirm: bool) -> String {
        let (Some(line), Ok(total)) = (self.line(book), self.total()) else {
            return empty("품목과 예산을 다시 확인하세요.");
        };
        let after = line.balance().checked_sub(total).unwrap_or(Money::ZERO);
        let mut html = format!(
            r#"<div class="expense-band"><span>{}학기 · {}</span><strong>합계 {total}</strong></div>
            <p>통과 후 잔액　{} → <b>{after}</b></p>"#,
            line.semester,
            plain(&line.name),
            line.balance()
        );
        if total.won() >= book.joint_won.unwrap_or(500000) {
            html += r#"<p class="expense-warn">공동 과제 금액 기준에 해당합니다. 세칙 제11조에 따라 공동 과제로 등록하세요.</p>"#;
        }
        if !confirm {
            let opts: String = Payment::ALL
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    format!(
                        r#"<option value="{i}" {}>{}</option>"#,
                        if *p == self.payment { "selected" } else { "" },
                        p.label()
                    )
                })
                .collect();
            html += &format!(
                r#"<label>지급 방식<select id="expense-payment">{opts}</select></label>
                <label>이해관계 신고<input id="expense-disclosure" value="{}" maxlength="300" placeholder="본인·가까운 사람에게 지급되는 경우 관계를 적고, 없으면 ‘해당 없음’"></label>"#,
                plain(&self.disclosure)
            );
            if let Some(q) = &self.quote {
                html += &format!(
                    r#"<div class="row"><span>첨부된 견적서　{}</span><button id="expense-clear">첨부 해제</button></div>"#,
                    plain(&q.name)
                );
            } else {
                html += r#"<label>견적서 첨부 · PDF, PNG, JPG 1개, 최대 100MB<input id="expense-upload" type="file" accept=".pdf,.jpeg,.jpg,.png"></label>"#;
            }
            html += r#"<section class="pc-rules"><h3>규칙 검사 <small>제출 기준</small></h3><div class="expense-check" id="expense-check" role="status"></div></section>"#;
            html += &crate::precheck::slot(true, self.subject(book).is_some());
        } else {
            html += &format!(
                "<h3>{}</h3><p>{} · {} · {}</p><p>{}</p>",
                plain(&self.title),
                plain(book.department.as_deref().unwrap_or_default()),
                plain(&self.date),
                self.payment.label(),
                plain(&self.purpose)
            );
            for row in &self.rows {
                let item = row.item();
                html += &format!(
                    "<article><span>{} · {}</span><span>{} × {}</span><b>{}</b></article>",
                    plain(&item.name),
                    plain(&item.vendor),
                    item.unit_price.parse::<Money>().unwrap_or(Money::ZERO),
                    item.quantity,
                    item.amount().unwrap_or(Money::ZERO)
                );
            }
            html += &format!(
                r#"<p>이해관계　{}<br>견적서　{}</p>
                <p class="expense-check">사전 점검 통과 · 제출 후에는 수정할 수 없습니다. 두 사람이 승인하면 {total}이 예약됩니다.</p>"#,
                plain(&self.disclosure),
                self.quote
                    .as_ref()
                    .map_or_else(|| "미첨부".into(), |q| plain(&q.name))
            );
        }
        html
    }
    pub fn render(&self, book: &Book) -> String {
        let mut html = String::from(r#"<section class="expense" id="expense-form"><ol>"#);
        for (i, label) in ["기본 정보", "예산 항목", "지출 내역", "첨부·점검"]
            .iter()
            .enumerate()
        {
            html += &format!(
                r#"<li aria-current="{}"><b>{}</b> {label}</li>"#,
                if self.step.min(3) == i {
                    "step"
                } else {
                    "false"
                },
                i + 1
            );
        }
        html += "</ol>";
        html += &match self.step {
            0 => self.basics(book),
            1 => self.choices(book),
            2 => self.items(book),
            _ => self.final_step(book, self.step == 4),
        };
        html += r#"<p id="expense-error" role="alert" hidden></p><footer>"#;
        if self.step > 0 {
            html += r#"<button id="expense-prev">이전</button>"#;
        }
        let label = match self.step {
            4 => "결재 요청",
            3 => "제출 내용 확인",
            _ => "다음",
        };
        html + &format!(
            r#"<button class="primary" id="expense-next">{label}</button></footer></section>"#
        )
    }
}
