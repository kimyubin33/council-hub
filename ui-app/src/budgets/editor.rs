use super::*;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
pub struct Row {
    pub department: String,
    pub name: String,
    pub amount: String,
}

#[derive(Default)]
pub struct Form {
    pub amounts: Vec<String>,
    pub rows: Vec<Row>,
    pub reason: String,
    #[cfg(target_arch = "wasm32")]
    pub request: Option<Value>,
}

impl Desk {
    pub fn start(&mut self) {
        let Some(p) = self.period().filter(|p| !p.pending) else {
            return;
        };
        if !self.data.as_ref().is_some_and(|d| d.can_propose) {
            return;
        }
        let mut form = Form {
            amounts: p.lines.iter().map(|l| won(l.balance.allocated)).collect(),
            ..Form::default()
        };
        if p.lines.is_empty() {
            form.rows.push(Row::default());
        }
        self.form = Some(form);
    }
    pub fn edit(&self) -> Option<String> {
        let (data, p, form) = (self.data.as_ref()?, self.period()?, self.form.as_ref()?);
        let mut html = format!(
            r#"<section id="budget-edit"><p>{}학기 · 현재 총예산 {}<br>항목별로 변경 후 배정액을 입력하세요. 결재가 끝나면 적용됩니다.</p>"#,
            self.semester,
            won(p.balance.allocated)
        );
        for (i, (line, amount)) in p.lines.iter().zip(&form.amounts).enumerate() {
            let b = &line.balance;
            html += &format!(
                r#"<label class="budget-existing"><span>{} · {}<small>현재 {} · 최소 {}</small></span>
                <input id="budget-old-{i}" inputmode="numeric" maxlength="30" value="{}"></label>"#,
                plain(&line.department),
                plain(&line.name),
                won(b.allocated),
                won(b.spent + b.reserved),
                plain(amount)
            );
        }
        for (i, row) in form.rows.iter().enumerate() {
            let mut options = String::new();
            for d in &data.departments {
                let selected = if row.department == d.id.to_string() {
                    "selected"
                } else {
                    ""
                };
                options += &format!(
                    r#"<option value="{}" {selected}>{}</option>"#,
                    d.id,
                    plain(&d.name)
                );
            }
            html += &format!(
                r#"<div class="budget-new">
               <label>부서<select id="budget-dept-{i}">{options}</select></label>
               <label>항목명<input id="budget-name-{i}" maxlength="60" value="{}" placeholder="예시) 장소 대여"></label>
               <label>배정액(원)<input id="budget-new-{i}" inputmode="numeric" maxlength="30" value="{}" placeholder="0"></label>
               <button class="text-button" id="budget-remove-{i}" aria-label="새 항목 {} 삭제">삭제</button></div>"#,
                plain(&row.name),
                plain(&row.amount),
                i + 1
            );
        }
        html += &format!(
            r#"<button id="budget-add">＋ 항목 추가</button>
            <label>편성·변경 사유<input id="budget-reason" maxlength="500" value="{}" placeholder="결재자가 확인할 사유를 한 줄로 입력하세요."></label>
            <p id="budget-error" role="alert" hidden></p>
            <div class="budget-actions"><button id="budget-cancel">취소</button><button class="primary" id="budget-preview">변경 내용 확인</button></div></section>"#,
            plain(&form.reason)
        );
        Some(html)
    }

    pub fn preview(&self) -> Result<(Value, String), String> {
        let data = self.data.as_ref().ok_or("예산을 다시 불러오세요.")?;
        let p = self.period().ok_or("학기를 선택하세요.")?;
        let form = self.form.as_ref().ok_or("입력 내용을 확인하세요.")?;
        let reason = form.reason.trim();
        if reason.is_empty() || reason.chars().count() > 500 || reason.chars().any(char::is_control)
        {
            return Err("편성·변경 사유를 500자 이내 한 줄로 입력하세요.".into());
        }
        let mut lines = Vec::new();
        let mut after = i128::from(p.balance.allocated);
        let mut seen = HashSet::new();
        let mut changes = String::new();
        let mut push = |id: DepartmentId, dept: &str, name: &str, old: i64, next: i64| {
            after += i128::from(next) - i128::from(old);
            lines.push(json!({"department_id":id,"name":name,"amount":next.to_string()}));
            changes += &format!(
                r#"<li><span>{} · {}</span><strong>{} → {}</strong></li>"#,
                plain(dept),
                plain(name),
                won(old),
                won(next)
            );
        };
        for (l, input) in p.lines.iter().zip(&form.amounts) {
            seen.insert((l.department_id, l.name.as_str()));
            let amount = input
                .parse::<Money>()
                .map_err(|e| format!("{} · {e}", l.name))?
                .won();
            if amount < l.balance.spent + l.balance.reserved {
                return Err(format!(
                    "{} 배정액은 집행액과 결의 중 금액의 합계 이상이어야 합니다.",
                    l.name
                ));
            }
            if amount != l.balance.allocated {
                push(
                    l.department_id,
                    &l.department,
                    &l.name,
                    l.balance.allocated,
                    amount,
                );
            }
        }
        for (i, row) in form.rows.iter().enumerate() {
            let d = data
                .departments
                .iter()
                .find(|d| d.id.to_string() == row.department)
                .ok_or("부서를 선택하세요.")?;
            let name = row.name.trim();
            if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
                return Err(format!(
                    "새 항목 {}의 이름을 60자 이내로 입력하세요.",
                    i + 1
                ));
            }
            if !seen.insert((d.id, name)) {
                return Err(format!("{}에 같은 이름의 항목이 있습니다.", d.name));
            }
            let amount = row
                .amount
                .parse::<Money>()
                .map_err(|e| format!("{name} · {e}"))?
                .won();
            if amount == 0 {
                return Err("새 항목 배정액은 1원 이상이어야 합니다.".into());
            }
            push(d.id, &d.name, name, 0, amount);
        }
        if !(1..=100).contains(&lines.len()) {
            return Err("한 번에 1~100개 항목을 변경할 수 있습니다.".into());
        }
        let after =
            i64::try_from(after).map_err(|_| "학기 총예산이 저장 가능한 범위를 넘습니다.")?;
        let html = format!(
            r#"<section id="budget-edit"><p>{}학기 총예산</p><h3>{} → {}</h3>
            <ul>{changes}</ul><p>{}</p><p>학회장과 부학회장의 공동 결재를 요청합니다. 제출 후에는 내용을 수정할 수 없습니다.</p>
            <p id="budget-error" role="alert" hidden></p>
            <div class="budget-actions"><button id="budget-back">수정</button><button id="budget-send" class="primary">결재 요청</button></div></section>"#,
            p.semester,
            won(p.balance.allocated),
            won(after),
            plain(reason)
        );
        Ok((
            json!({"semester":p.semester,"revision":p.revision,"reason":reason,"lines":lines}),
            html,
        ))
    }
}
