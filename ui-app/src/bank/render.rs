use super::*;
use crate::{
    ledger::grouped,
    view::{empty, plain},
};
use std::collections::HashMap;

fn won(s: &str) -> String {
    s.parse::<i128>()
        .map(|n| format!("{}원", grouped(n)))
        .unwrap_or_else(|_| "확인 필요".into())
}
fn signed(s: &str) -> String {
    let word = if s.starts_with('-') {
        "출금"
    } else {
        "입금"
    };
    format!("{word} {}", won(s.trim_start_matches('-')))
}
fn flag(m: &Month) -> (&'static str, &'static str) {
    if m.closed {
        ("ok", "마감 완료")
    } else if m.difference != "0" {
        ("warn", "차액 발생")
    } else if m.pending + m.unpaired > 0 {
        ("warn", "확인 필요")
    } else {
        ("ok", "대조 일치")
    }
}
fn balances(m: &Month) -> String {
    let (class, status) = flag(m);
    format!(
        r#"<section class="glass bk-totals {class}"><div>통장 잔액<b>{}</b></div><div>장부 예금 잔액<b>{}</b></div>
      <div>차이<b>{}</b></div><strong>{status}</strong></section>"#,
        won(&m.bank_balance),
        won(&m.book_balance),
        won(&m.difference)
    )
}
impl Desk {
    pub fn main(&self, term: &str) -> String {
        let home = self.file.is_none() && self.detail.is_none();
        let back = if home { "예산" } else { "월별 결과" };
        let mut html = format!(
            r#"<section id="bk" aria-busy="{}"><header class="row"><div><small>{term} · 회계</small><h1>통장 대조</h1></div>
          <div class="budget-actions"><button id="bk-back">{back}</button><button id="bk-refresh">새로고침</button><button id="cl-open">마감·결산</button></div></header>
          <p id="bk-error" role="alert" {}>{}</p>"#,
            self.busy,
            if self.error.is_some() { "" } else { "hidden" },
            plain(self.error.as_deref().unwrap_or_default())
        );
        if let Some(text) = self.notice {
            html += &format!(r#"<p class="budget-notice" role="status">{text}</p>"#)
        }
        if self.busy {
            return html + &empty("통장 대조 자료를 확인하고 있습니다.") + "</section>";
        }
        let Some(index) = &self.overview else {
            return html + "</section>";
        };
        if let Some(file) = &self.file {
            html += &self.preview(index, file);
        } else if let Some(detail) = &self.detail {
            if let Some(month) = index.months.iter().find(|m| m.id == detail.id) {
                html += &self.compare(detail, month);
            }
        } else {
            if index.edit {
                html += r#"<div class="glass bk-upload"><div><h3>은행 거래내역 불러오기</h3>
                  <p>한 달치 CSV 또는 엑셀 첫 시트 · 5MB 이하</p><small>파일은 이 기기에서 읽습니다. 열과 금액을 확인한 뒤 선택한 거래 정보만 저장합니다.</small></div>
                  <button class="primary" id="bk-pick">파일 선택</button>
                  <input id="bk-file" hidden type="file" accept=".csv,.xlsx,.xls"></div>"#;
            }
            html += r#"<div class="row bk-heading"><h3>월별 대조 결과</h3><small>모든 구성원에게 공개</small></div>"#;
            if index.months.is_empty() {
                html += &empty("아직 등록된 대조 결과가 없습니다.")
            }
            for m in &index.months {
                let button = if index.cashier {
                    format!(r#"<button id="bk-detail-{}">상세 대조 ↗</button>"#, m.id)
                } else {
                    String::new()
                };
                html += &format!(
                    r#"<article class="glass bk-month"><div class="row"><div><h3>{}　<small>담당 {}</small></h3>
                    <small>마지막 처리 {} · {}차</small></div>{button}</div>{}
                    <p>통장 {}건　·　연결 {}건　·　사유 기록 {}건　·　미처리 통장 {}건 / 장부 {}건</p></article>"#,
                    plain(&m.month),
                    plain(&m.operator),
                    plain(&m.updated),
                    m.revision,
                    balances(m),
                    m.total,
                    m.paired,
                    m.noted,
                    m.pending,
                    m.unpaired
                );
            }
            html += "<small>차이는 통장 잔액에서 해당 월 말까지의 장부 예금 잔액을 뺀 금액입니다. 입출금이 추가되면 새로고침하세요.</small>";
        }
        html + "</section>"
    }

    fn preview(&self, index: &Overview, p: &Preview) -> String {
        let width = p.grid.first().map_or(0, Vec::len);
        let mut h = format!(
            r#"<div class="glass bk-map"><h3>거래 열 지정</h3><div class="bk-grid">
          <label>은행 이름<input list="bk-choices" id="bk-name" maxlength="40" placeholder="은행 이름 입력 또는 선택" value="{}"></label>
          <datalist id="bk-choices">{}</datalist><label>첫 거래 행<input id="bk-first" type="number" min="1" max="101" value="{}"></label></div>
          <small id="bk-preset">기존 은행을 선택하면 저장된 열 순서를 적용합니다. 계좌번호는 입력하지 마세요.</small>
          <h4>처음 5행 미리보기</h4><div class="bk-sheet"><table><thead><tr><th>행</th>"#,
            plain(&p.bank),
            index
                .presets
                .iter()
                .map(|b| format!(r#"<option value="{}"></option>"#, plain(&b.bank)))
                .collect::<String>(),
            p.columns.skip + 1
        );
        for n in 1..=width {
            h += &format!("<th>{n}열</th>")
        }
        h += "</tr></thead><tbody>";
        for (i, row) in p.grid.iter().take(5).enumerate() {
            h += &format!("<tr><th>{}</th>", i + 1);
            for value in row {
                h += &format!(
                    "<td>{}</td>",
                    plain(&value.chars().take(120).collect::<String>())
                )
            }
            h += "</tr>";
        }
        h += r#"</tbody></table></div><div class="bk-grid bk-columns">"#;
        for (i, label) in ["거래일", "입금", "출금", "잔액", "적요"]
            .iter()
            .enumerate()
        {
            h += &format!(r#"<label>{label}<select id="bk-col-{i}">"#);
            for n in 0..width {
                let header = p
                    .columns
                    .skip
                    .checked_sub(1)
                    .and_then(|k| p.grid.get(k))
                    .and_then(|row| row.get(n))
                    .cloned()
                    .unwrap_or_default();
                let header = plain(&header.chars().take(15).collect::<String>());
                h += &format!(
                    r#"<option value="{n}" {}>{}열　{header}</option>"#,
                    if p.columns.fields[i] == n {
                        "selected"
                    } else {
                        ""
                    },
                    n + 1
                );
            }
            h += "</select></label>";
        }
        h += "</div>";
        if let Some(s) = &p.ready {
            let old = self.previous(s);
            let last = &s.rows[s.rows.len() - 1];
            h += &format!(
                r#"<p class="bk-check">{} · {} ~ {}　 {}건　최종 잔액 <b>{}</b></p>"#,
                plain(&s.bank),
                plain(&s.rows[0].date),
                plain(&last.date),
                s.rows.len(),
                won(&last.balance)
            );
            if old.is_some() {
                h += r#"<p class="bk-warn">이 달의 대조 결과가 이미 있습니다. 다시 등록하면 기존 기록은 보관하고 새 거래내역으로 연결을 다시 계산합니다.</p>"#;
            }
            let month = last.date.get(..7).unwrap_or_default();
            let before = index
                .months
                .iter()
                .filter(|m| m.month.as_str() < month)
                .take_while(|m| m.mine)
                .count();
            let after = index
                .months
                .iter()
                .rev()
                .filter(|m| m.month.as_str() > month)
                .take_while(|m| m.mine)
                .count();
            if before + after >= 2 {
                let next = index.alternate.as_deref().map_or_else(
                    || "다른 총무부장에게 요청하세요.".to_owned(),
                    |s| format!("다음 순번은 {} 님입니다.", plain(s)),
                );
                h += &format!(
                    r#"<p class="bk-warn">이 달을 맡으면 통장 대조를 세 번 이상 연속으로 맡게 됩니다. {next} (세칙 제10조)</p>"#
                );
            }
            h += &format!(
                r#"<footer><button id="bk-edit">열 다시 지정</button><button id="bk-import" class="primary">{}</button></footer>"#,
                if old.is_some() {
                    "이번 달 자료 교체"
                } else {
                    "저장하고 대조 시작"
                }
            );
        } else {
            h += r#"<footer><button id="bk-validate" class="primary">거래내역 확인</button></footer>"#;
        }
        h + "</div>"
    }

    fn compare(&self, d: &Detail, m: &Month) -> String {
        let mut h = format!(
            r#"<div class="row bk-heading"><div><h3>{} · {}</h3><small>같은 입출금 방향과 금액을 기준으로 앞뒤 3일까지 자동 연결합니다.</small></div>{}</div>
            <div class="bk-panes"><section><h4>통장 내역 <span>미처리 {}건</span></h4><div id="bk-left" class="glass bk-list">"#,
            plain(&m.month),
            plain(&d.bank),
            if d.edit {
                r#"<button id="bk-auto">남은 거래 자동 연결</button>"#
            } else {
                ""
            },
            m.pending
        );
        let mut pairs = HashMap::new();
        let order: HashMap<_, _> = d.postings.iter().map(|p| (p.id, p.seq.as_str())).collect();
        let mut indices = (0..d.rows.len()).collect::<Vec<_>>();
        indices.sort_by_key(|&i| d.links[i].is_some());
        for i in indices {
            let r = &d.rows[i];
            let link = d.links[i].as_ref();
            let n = i + 1;
            let (class, state) = match link {
                None => ("pending", "미연결".into()),
                Some(Link::Missing { reason }) => {
                    ("noted", format!("장부에 없음 · {}", plain(reason)))
                }
                Some(link @ (Link::Auto { entry } | Link::Manual { entry })) => {
                    pairs.insert(*entry, n);
                    let mode = if matches!(link, Link::Auto { .. }) {
                        "자동"
                    } else {
                        "수동"
                    };
                    (
                        "matched",
                        format!(
                            "{mode} · 전표 {}번",
                            plain(order.get(entry).copied().unwrap_or("–"))
                        ),
                    )
                }
            };
            let action = if !d.edit {
                String::new()
            } else if link.is_some() {
                format!(r#"<button class="bk-reset" id="bk-undo-{i}">해제</button>"#)
            } else {
                format!(
                    r#"<button class="bk-select" id="bk-row-{i}" aria-pressed="{}">선택</button>"#,
                    self.row == Some(i)
                )
            };
            h += &format!(
                r#"<div class="bk-item {class}"><div><small>{n}행 · {}</small><b>{}</b><span>{}</span></div><div><strong>{}</strong><small>잔액 {}</small></div>{action}</div>"#,
                plain(&r.date),
                if r.memo.is_empty() {
                    "적요 없음".into()
                } else {
                    plain(&r.memo)
                },
                state,
                signed(&r.delta),
                won(&r.balance)
            );
        }
        h += &format!(
            r#"</div></section><section><h4>장부 예금 전표 <span>미연결 {}건</span></h4><div id="bk-right" class="glass bk-list">"#,
            m.unpaired
        );
        let mut books = d.postings.iter().collect::<Vec<_>>();
        books.sort_by_key(|p| (pairs.contains_key(&p.id), !p.date.starts_with(&m.month)));
        for p in &books {
            let (class, state, button) = if let Some(n) = pairs.get(&p.id) {
                ("matched", format!("통장 {n}행"), String::new())
            } else {
                let (class, title) = if p.date.starts_with(&m.month) {
                    ("pending", "미연결")
                } else {
                    ("noted", "인접 월 후보")
                };
                let button = if d.edit {
                    format!(
                        r#"<button class="bk-select" id="bk-post-{}" aria-pressed="{}">선택</button>"#,
                        p.id,
                        self.entry == Some(p.id)
                    )
                } else {
                    String::new()
                };
                (class, title.into(), button)
            };
            h += &format!(
                r#"<div class="bk-item {class}"><div><small>전표 {}번 · {}</small><b>{}</b><span>{state}</span></div><strong>{}</strong>{button}</div>"#,
                plain(&p.seq),
                plain(&p.date),
                plain(&p.description),
                signed(&p.delta)
            );
        }
        if books.is_empty() {
            h += &empty("대조할 예금 전표가 없습니다.")
        }
        h += "</div></section></div>";
        if d.edit {
            let row = self.row.and_then(|i| d.rows.get(i).map(|r| (i, r)));
            let entry = books.iter().find(|p| Some(p.id) == self.entry);
            let left = row
                .map(|(i, r)| format!("통장 {}행 · {}", i + 1, signed(&r.delta)))
                .unwrap_or_else(|| "통장 내역 선택".into());
            let right = entry
                .map(|p| format!("전표 {}번 · {}", plain(&p.seq), signed(&p.delta)))
                .unwrap_or_else(|| "장부 전표 선택".into());
            let compatible = matches!((row,entry),(Some((_,r)),Some(p)) if r.delta==p.delta);
            h += &format!(
                r#"<div class="row bk-actions"><div><b>{left}　↔　{right}</b><small>{}</small></div><div class="budget-actions">
            <button id="bk-missing" {}>장부에 없음 · 사유 기록</button><button id="bk-pair" class="primary" {}>수동 연결</button></div></div>"#,
                if row.is_some() && entry.is_some() && !compatible {
                    "방향과 금액이 같은 거래끼리만 연결할 수 있습니다."
                } else {
                    "수동 연결은 날짜가 3일 넘게 차이나도 가능합니다."
                },
                if row.is_some() { "" } else { "disabled" },
                if compatible { "" } else { "disabled" }
            );
        }
        h += &balances(m);
        h += &format!(
            r#"<small>{}　·　연결 {}건 / 사유 기록 {}건　·　{} 기준</small>"#,
            if m.closed {
                "마감된 달입니다."
            } else if flag(m).0 == "ok" {
                "통장 대조 조건을 충족했습니다."
            } else {
                "차액이나 미처리 거래가 있으면 마감할 수 없습니다."
            },
            m.paired,
            m.noted,
            plain(&m.updated)
        );
        h
    }
}
