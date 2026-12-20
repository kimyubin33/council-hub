use crate::{
    bank::import::{self, Grid},
    ledger::grouped,
    view::{empty, plain},
};
use core_accounting::{bank::Columns, expense::planned_date, opening::Opening};
use core_types::{DocumentId, Money};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Status {
    pub opened: bool,
    pub pending: bool,
    pub can_request: bool,
    pub today: String,
    pub request: Option<Request>,
}
#[derive(Deserialize)]
pub struct Request {
    pub id: DocumentId,
    pub data: Opening,
    review: bool,
}

#[derive(Default)]
pub struct Desk {
    pub status: Option<Status>,
    pub date: String,
    pub initial: String,
    pub verified: String,
    pub file: Option<(Grid, Columns)>,
    pub ready: Option<Opening>,
    pub error: Option<String>,
    pub busy: bool,
    #[cfg(target_arch = "wasm32")]
    pub retry: Option<serde_json::Value>,
}

fn amount(s: &str) -> Result<String, String> {
    s.trim()
        .parse::<Money>()
        .map(|m| m.won().to_string())
        .map_err(|_| {
            "기초 잔액과 통장 확인액을 모두 원 단위로 입력하세요. 0원이라면 0을 입력하세요."
                .to_string()
        })
}
pub fn won(s: &str) -> String {
    s.parse::<i128>()
        .map(|n| format!("{}원", grouped(n)))
        .unwrap_or_else(|_| "확인 필요".into())
}
impl Desk {
    pub fn preview(&self) -> Result<Opening, String> {
        let s = self
            .status
            .as_ref()
            .filter(|s| s.can_request)
            .ok_or("현재 개시 요청을 할 수 없습니다.")?;
        let today = planned_date(&s.today).ok_or("날짜를 확인할 수 없습니다.")?;
        let mut p = Opening {
            date: self.date.clone(),
            initial: amount(&self.initial)?,
            verified: amount(&self.verified)?,
            rows: match &self.file {
                Some((grid, c)) => import::movements(grid, c)?,
                None => vec![],
            },
        };
        if let Err(e) = p.check(today) {
            p.rows.reverse();
            if p.check(today).is_err() {
                return Err(e);
            }
        }
        Ok(p)
    }
    pub fn main(&self, term: &str) -> String {
        let mut html = format!(
            r#"<section id="op" aria-busy="{}"><header class="row"><div><small>{term} · 회계</small><h1>장부 개시</h1></div>
        <div class="budget-actions"><button id="op-back">장부</button><button id="op-refresh">새로고침</button></div></header>"#,
            self.busy
        );
        if let Some(e) = &self.error {
            html += &format!(r#"<p role="alert" class="op-alert">{}</p>"#, plain(e));
        }
        if self.busy {
            return html + &empty("개시 자료를 확인하고 있습니다.") + "</section>";
        }
        let Some(s) = &self.status else {
            return html + "</section>";
        };
        if let Some(req) = &s.request {
            let state = if s.opened {
                "개시 완료"
            } else {
                "공동 결재 중"
            };
            html += &format!(
                r#"<div class="row"><div><h3>{state}</h3><small>장부 시작일 {} · 승인 요청 당시의 내역입니다.</small></div>
                <button id="op-review" data-id="{}" {}>개시 요청서 보기</button></div>"#,
                plain(&req.data.date),
                req.id,
                if req.review { "" } else { "hidden" }
            );
            html += &summary(&req.data);
        } else if s.opened {
            html +=
                &empty("이미 사용 중인 장부입니다. 임기가 바뀌어도 잔액을 다시 입력하지 않습니다.");
        } else if s.pending {
            html += &empty("다른 임기에서 개시 요청을 검토 중입니다.")
        } else if !s.can_request {
            html += &empty("개시 전입니다. 결재를 대행하지 않는 총무부장이 요청할 수 있습니다.")
        } else if let Some(p) = &self.ready {
            html += &format!(
                r#"<div class="row"><h3>개시 자료 미리보기</h3><button id="op-edit">입력 수정</button></div>
                <small>장부 시작일 {} · 적요는 모든 공식 기록 열람자에게 보입니다. 개인 정보와 계좌번호를 확인하세요.</small>"#,
                plain(&p.date)
            );
            html += &summary(p);
            html += r#"<footer><small>조직에서 한 번만 개시할 수 있습니다.</small><button class="primary" id="op-send">공동 결재 요청</button></footer>"#;
        } else {
            html += &self.form(s)
        }
        html + "</section>"
    }

    fn form(&self, s: &Status) -> String {
        let mut h = format!(
            r#"<article class="glass"><h3>시작 잔액 확인</h3>
        <p>이전 거래가 없으면 시작일의 통장 잔액을 두 칸에 똑같이 입력하세요. 이전 장부가 있으면 첫 거래 직전 잔액과 마지막 거래 직후의 통장 잔액을 입력하세요.</p>
        <div class="op-form"><label>장부 시작일<input id="op-date" type="date" value="{}" max="{}"></label>
        <label>기초 잔액(원)<input id="op-initial" inputmode="numeric" maxlength="26" placeholder="첫 거래 직전" value="{}"></label>
        <label>통장 확인액(원)<input id="op-verified" inputmode="numeric" maxlength="26" placeholder="마지막 거래 직후" value="{}"></label></div></article>
        <article class="glass"><div class="row"><h3>기존 장부 가져오기 (선택)</h3>
        <input type="file" hidden id="op-file" accept=".xlsx,.xls,.csv"><div class="budget-actions"><button id="op-pick">파일 선택</button>{}</div></div>
        <p>엑셀 첫 시트 또는 CSV · 최대 5MB, 2,000건. 날짜와 금액을 확인한 뒤 다섯 열의 거래만 전송합니다. 합계 행은 제거하세요.</p>"#,
            plain(&self.date),
            plain(&s.today),
            plain(&self.initial),
            plain(&self.verified),
            if self.file.is_some() {
                r#"<button id="op-clear">파일 해제</button>"#
            } else {
                ""
            }
        );
        if let Some((grid, c)) = &self.file {
            h += r#"<div class="op-form">"#;
            for (i, label) in ["거래일", "수입", "지출", "잔액", "적요"]
                .iter()
                .enumerate()
            {
                h += &format!(r#"<label>{label}<select id="op-col-{i}">"#);
                for n in 0..grid.first().map_or(0, Vec::len) {
                    let key = grid
                        .get(c.skip.saturating_sub(1))
                        .and_then(|r| r.get(n))
                        .map_or("", String::as_str);
                    h += &format!(
                        r#"<option value="{n}" {}>{}열 {}</option>"#,
                        if n == c.fields[i] { "selected" } else { "" },
                        n + 1,
                        plain(&key.chars().take(20).collect::<String>())
                    );
                }
                h += "</select></label>";
            }
            h += &format!(
                r#"<label>첫 거래 행<input id="op-first" type="number" min="1" max="101" value="{}"></label></div>
            <details><summary>원본 첫 8행 확인</summary><div class="op-table"><table><tbody>"#,
                c.skip + 1
            );
            for (i, row) in grid.iter().take(8).enumerate() {
                h += &format!("<tr><th>{}</th>", i + 1);
                for v in row {
                    h += &format!(
                        "<td>{}</td>",
                        plain(&v.chars().take(60).collect::<String>())
                    )
                }
                h += "</tr>";
            }
            h += "</tbody></table></div></details>";
        }
        h + r#"</article><footer><small>기초 잔액은 수입에 포함되지 않습니다.</small><button id="op-preview" class="primary">잔액 검증 및 미리보기</button></footer>"#
    }
}

pub(crate) fn summary(p: &Opening) -> String {
    let Ok(t) = p.check(time::Date::MAX) else {
        return empty("개시 자료를 확인할 수 없습니다.");
    };
    let mut h = format!(
        r#"<article class="glass"><div class="op-stats"><div>기초 잔액<b>{}</b></div><div>수입<b>{}원</b></div>
        <div>지출<b>{}원</b></div><div>통장 확인액<b>{}</b></div></div>
        <div class="row"><h3>이전 거래 {}건</h3><span class="tag green">차액 0원</span></div>"#,
        won(&p.initial),
        grouped(t.income),
        grouped(t.expense),
        won(&p.verified),
        p.rows.len()
    );
    if !p.rows.is_empty() {
        h += r#"<div class="op-table"><table><thead><tr><th>순서</th><th>거래일</th><th>적요</th><th>수입</th><th>지출</th><th>잔액</th></tr></thead><tbody>"#;
        for (i, r) in p.rows.iter().enumerate() {
            let (inc, out) = if let Some(n) = r.delta.strip_prefix('-') {
                ("–".into(), won(n))
            } else {
                (won(&r.delta), "–".into())
            };
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{inc}</td><td>{out}</td><td>{}</td></tr>",
                i + 1,
                plain(&r.date),
                plain(&r.memo),
                won(&r.balance)
            )
        }
        h += "</tbody></table></div><p>이전 거래는 수입·지출과 통장 대조에 반영되며 현재 예산에 자동 배정되지 않습니다.</p>";
    }
    h + "</article>"
}

#[cfg(test)]
mod tests {
    use super::*;
    fn form() -> Desk {
        Desk {
            status: Some(Status {
                opened: false,
                pending: false,
                can_request: true,
                today: "2026-12-19".into(),
                request: None,
            }),
            initial: "200,000".into(),
            verified: "880000".into(),
            date: "2026-03-01".into(),
            ..Desk::default()
        }
    }
    #[test]
    fn real_xlsx_maps_reordered_columns_and_cached_balances() -> Result<(), String> {
        let mut d = form();
        let mut grid = import::read(
            "장부.xlsx",
            include_bytes!("../../docs/examples/previous-ledger.xlsx"),
        )?;
        let cols = import::guess(&grid);
        assert_eq!(cols.fields, [1, 3, 4, 5, 2]);
        assert_eq!(cols.skip, 5);
        grid[5..].reverse();
        d.file = Some((grid, cols));
        let data = d.preview()?;
        assert_eq!(data.rows.len(), 120);
        assert_eq!(data.rows[0].date, "2026-03-01");
        let t = data.check(time::Date::MAX)?;
        assert_eq!((t.income, t.expense, t.balance), (1000000, 320000, 880000));
        assert!(d.main("임기").contains("op-first"));
        d.ready = Some(data);
        assert!(d.main("임기").contains("차액 0원"));
        Ok(())
    }
    #[test]
    fn balance_only_requires_an_explicit_confirmed_amount_and_escapes_memos() -> Result<(), String>
    {
        let mut d = form();
        assert!(d.preview().is_err());
        d.verified = "200000".into();
        assert!(d.preview()?.rows.is_empty());
        d.initial.clear();
        assert!(d.preview().is_err());
        d.initial = "0".into();
        let grid = import::read(
            "장부.csv",
            "날짜,수입,지출,잔액,적요\n2026-03-02,200000,0,200000,<img>".as_bytes(),
        )?;
        d.file = Some((grid.clone(), import::guess(&grid)));
        assert!(summary(&d.preview()?).contains("&lt;img&gt;"));
        Ok(())
    }
}
