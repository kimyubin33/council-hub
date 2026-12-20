//! All mutations run under the approval timeline's term lock. Only the original
//! spender can submit evidence. A separate treasurer reviews it and posts it.
mod archive;
pub(super) mod posting;
mod read;
use super::*;
use core_accounting::{ApprovalRef, Details, Original, Receipt, Upload};
use core_approval::{Document, Draft};
use core_types::{DocumentId, DocumentVersionId, ExpenseId, FileVersionId, Money, ReceiptId};
pub(super) use read::{expense, original, queue};
use serde::Deserialize;
use time::Date;

#[derive(Debug, Clone, Copy)]
pub(super) enum Action {
    Upload,
    Deliver,
    Confirm,
    Mismatch,
    Exclude,
    Lost,
    Settle,
    Finalize,
    Bind,
    Sample,
    Inspect,
}

fn typed<T: TryFrom<Uuid>>(id: Uuid) -> AuthResult<T> {
    T::try_from(id).map_err(|_| INTERNAL)
}
fn money(n: i64) -> AuthResult<Money> {
    Money::new(n).map_err(|_| INVALID)
}
pub(super) fn staff(m: &Member) -> bool {
    matches!(
        m.role,
        Role::President | Role::VicePresident | Role::Treasurer | Role::Auditor
    )
}
#[derive(sqlx::FromRow)]
struct Expense {
    id: Uuid,
    department_id: Uuid,
    spender: Uuid,
    author_role: String,
    amount: i64,
    line_id: Uuid,
    document_id: Uuid,
    title: String,
    payment: String,
    status: Option<String>,
}
impl Expense {
    fn owner(&self, a: &Actor) -> AuthResult<()> {
        if self.spender != a.user()
            || !matches!(a.member.role, Role::Treasurer | Role::DeptLead)
            || a.member.department_id.map(Uuid::from) != Some(self.department_id)
        {
            return Err(DENIED);
        }
        Ok(())
    }
    fn editable(&self) -> AuthResult<()> {
        if self.status.as_deref().is_some_and(|s| s != "Returned") {
            return Err(CONFLICT);
        }
        Ok(())
    }
}
async fn load(a: &mut Actor) -> AuthResult<Expense> {
    let x: Expense = sqlx::query_as(
        "SELECT x.id,x.department_id,x.amount,x.payment,x.line_id,v.document_id,v.title,
        v.created_by AS spender,v.author_role::text AS author_role,
        CASE WHEN e.id IS NOT NULL THEN 'Posted' ELSE s.status END AS status
        FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
        JOIN budget_reservations h ON h.expense_id=x.id
        LEFT JOIN settlement_state s ON s.expense_id=x.id
        LEFT JOIN journal_entries e ON e.expense_id=x.id AND e.reverses_entry_id IS NULL
        WHERE x.org_id=$1 AND x.term_id=$2
        AND x.id=coalesce($3,(SELECT expense_id FROM receipts WHERE id=$4))",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(a.target.expense_id.map(Uuid::from))
    .bind(a.target.receipt_id.map(Uuid::from))
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(MISSING)?;
    if !staff(&a.member) && (x.spender != a.user() || !a.member.can_read_records()) {
        return Err(DENIED);
    }
    Ok(x)
}
pub(super) async fn change(
    a: &mut Actor,
    book: &Delegations,
    op: Action,
    body: Value,
) -> AuthResult<Value> {
    book.check_member(&a.member)?;
    if matches!(op, Action::Bind | Action::Sample | Action::Inspect) {
        return archive::manage(a, op, body).await;
    }
    let x = load(a).await?;
    if x.status.as_deref() == Some("Posted") {
        return Err(CONFLICT);
    }
    if matches!(op, Action::Confirm | Action::Mismatch | Action::Finalize) {
        if a.member.role != Role::Treasurer || x.spender == a.user() {
            return Err(DENIED);
        }
    } else {
        x.owner(a)?
    }
    match op {
        Action::Upload => capture(a, &x, input(body)?).await,
        Action::Settle => settle(a, book, &x, input(body)?).await,
        Action::Finalize if body == json!({}) => posting::finalize(a, book, &x).await,
        Action::Deliver | Action::Confirm | Action::Mismatch | Action::Lost | Action::Exclude => {
            paper(a, book, &x, op, body).await
        }
        _ => Err(INVALID),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    file: expenses::Quote,
    electronic: bool,
    #[serde(default)]
    all_corners: bool,
    #[serde(default)]
    sharp: bool,
    spent_on: String,
    vendor: String,
    amount: String,
    verified: bool,
}

async fn capture(a: &mut Actor, x: &Expense, r: Capture) -> AuthResult<Value> {
    x.editable()?;
    let (name, bytes) = r.file.decode()?;
    if !r.verified || (!r.electronic && bytes.starts_with(b"%PDF-")) {
        return Err(INVALID);
    }
    let (org, term, user) = (a.org(), a.term(), a.user());
    // A council may have more than one term during the same calendar year.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text,36))")
        .bind(org)
        .execute(&mut *a.tx)
        .await?;
    let (today, serial): (Date, i32) = sqlx::query_as(
        "SELECT t.day,coalesce((SELECT max(serial) FROM receipts
        WHERE org_id=$1 AND extract(year FROM captured_on)=extract(year FROM t.day)),0)+1
        FROM (SELECT (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date AS day) t",
    )
    .bind(org)
    .fetch_one(&mut *a.tx)
    .await?;
    let upload = Upload {
        id: ReceiptId::generate(),
        expense: typed(x.id)?,
        file: FileVersionId::generate(),
        spender: a.member.user_id,
        serial: serial.try_into().map_err(|_| INTERNAL)?,
        captured_on: today,
        kind: if r.electronic {
            Original::Electronic
        } else {
            Original::Photo {
                all_corners: r.all_corners,
                sharp: r.sharp,
            }
        },
    };
    let mut receipt = Receipt::capture(upload, &a.member, &bytes).map_err(|_| INVALID)?;
    let amount = r.amount.parse::<Money>().map_err(|_| INVALID)?;
    let spent_on = core_accounting::expense::planned_date(&r.spent_on).ok_or(INVALID)?;
    let vendor = nonempty(&r.vendor, 160)?;
    receipt
        .verify_details(Details {
            spent_on,
            vendor: vendor.into(),
            amount,
        })
        .map_err(|_| INVALID)?;
    let late = receipt.is_late().map_err(|_| INVALID)?;
    let id = Uuid::from(receipt.id());
    let duplicate:bool=sqlx::query_scalar("INSERT INTO receipts(id,org_id,term_id,expense_id,spender,
        captured_on,serial,number,electronic,file_id,filename,original,digest,spent_on,vendor,amount,late,duplicate)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,
        EXISTS(SELECT FROM receipts WHERE org_id=$2 AND (digest=$13 OR (spent_on=$14 AND vendor=$15 AND amount=$16))))
        RETURNING duplicate")
        .bind(id).bind(org).bind(term).bind(x.id).bind(user).bind(today).bind(serial).bind(receipt.number())
        .bind(r.electronic).bind(Uuid::from(receipt.file())).bind(name).bind(bytes).bind(receipt.digest().as_slice())
        .bind(spent_on).bind(vendor).bind(amount.won()).bind(late).fetch_one(&mut *a.tx).await.map_err(expenses::conflict)?;
    let result = json!({"id":id,"number":receipt.number(),"late":late,"duplicate":duplicate});
    audit(a, "RECEIPT_CAPTURED", "receipt", id, None, &result).await?;
    Ok(result)
}

#[derive(sqlx::FromRow)]
struct Evidence {
    id: Uuid,
    file_id: Uuid,
    serial: i32,
    captured_on: Date,
    electronic: bool,
    original: Vec<u8>,
    digest: Vec<u8>,
    spent_on: Date,
    vendor: String,
    amount: i64,
    status: String,
    delivered: bool,
    number: String,
    reviewer: Option<Uuid>,
    reviewer_department: Option<Uuid>,
    location: Option<String>,
    checked_at: Option<i64>,
    loss_id: Option<Uuid>,
}
async fn recover(a: &mut Actor, x: &Expense, id: Uuid) -> AuthResult<(Receipt, String)> {
    // Re-hash one immutable original at a time. Keep only metadata in memory
    // while the remaining receipts in a multi-file settlement are checked.
    let row: Evidence = sqlx::query_as(
        "SELECT r.*,s.status,s.reviewer,c.reviewer_department,s.location,s.delivered,s.loss_id,
        extract(epoch FROM c.created_at)::bigint AS checked_at FROM receipts r
        JOIN receipt_state s USING(id) LEFT JOIN receipt_checks c ON c.receipt_id=r.id
        WHERE r.id=$1 AND r.expense_id=$2 AND r.spender=$3",
    )
    .bind(id)
    .bind(x.id)
    .bind(x.spender)
    .fetch_one(&mut *a.tx)
    .await?;
    let owner = Member {
        user_id: typed(x.spender)?,
        department_id: Some(typed(x.department_id)?),
        archived: false,
        role: if x.author_role == "TREASURER" {
            Role::Treasurer
        } else {
            Role::DeptLead
        },
        ..a.member
    };
    let upload = Upload {
        id: typed(row.id)?,
        expense: typed(x.id)?,
        file: typed(row.file_id)?,
        spender: owner.user_id,
        serial: row.serial.try_into().map_err(|_| INTERNAL)?,
        captured_on: row.captured_on,
        kind: if row.electronic {
            Original::Electronic
        } else {
            Original::Photo {
                all_corners: true,
                sharp: true,
            }
        },
    };
    let mut r = Receipt::capture(upload, &owner, &row.original).map_err(|_| INTERNAL)?;
    if row.digest != r.digest() || row.number != r.number() {
        return Err(CONFLICT);
    }
    r.verify_details(Details {
        spent_on: row.spent_on,
        vendor: row.vendor,
        amount: money(row.amount)?,
    })
    .map_err(|_| INTERNAL)?;
    if row.delivered {
        r.submit_paper(&row.number).map_err(|_| INTERNAL)?
    }
    if row.status == "Confirmed" {
        // Replay the immutable role and department checked by the insert trigger.
        // Later roster changes do not invalidate evidence that was already reviewed.
        let reviewer = Member {
            user_id: typed(row.reviewer.ok_or(INTERNAL)?)?,
            role: Role::Treasurer,
            department_id: Some(typed(row.reviewer_department.ok_or(INTERNAL)?)?),
            ..owner
        };
        let mut historical = Delegations::new(
            owner.org_id,
            owner.term_id,
            row.checked_at
                .ok_or(INTERNAL)?
                .try_into()
                .map_err(|_| INTERNAL)?,
        );
        historical.replace_roster(&[reviewer])?;
        r.confirm(&historical, &reviewer, &row.location.ok_or(INTERNAL)?)
            .map_err(|_| CONFLICT)?;
    } else if row.status == "Lost" {
        let doc = store::load(a, typed(row.loss_id.ok_or(INTERNAL)?)?).await?;
        if doc.kind != "loss" {
            return Err(CONFLICT);
        }
        r.accept_loss(
            core_accounting::LossReport {
                receipt: r.id(),
                approval: reference(&doc.doc)?,
            },
            &doc.doc,
        )
        .map_err(|_| CONFLICT)?;
    }
    Ok((r, row.status))
}
fn reference(doc: &Document) -> AuthResult<ApprovalRef> {
    Ok(ApprovalRef {
        document: doc.id(),
        target: doc.versions().last().ok_or(INTERNAL)?.review.target,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    number: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Explanation {
    reason: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Storage {
    binder_id: Uuid,
}
async fn paper(
    a: &mut Actor,
    book: &Delegations,
    x: &Expense,
    op: Action,
    body: Value,
) -> AuthResult<Value> {
    let id = Uuid::from(a.target.receipt_id.ok_or(INVALID)?);
    let (mut r, status) = recover(a, x, id).await?;
    let (org, term, user) = (a.org(), a.term(), a.user());
    let action = match op {
        Action::Exclude if status == "Pending" => {
            x.editable()?;
            let e: Explanation = input(body)?;
            sqlx::query("INSERT INTO receipt_exclusions(receipt_id,reason) VALUES($1,$2)")
                .bind(id)
                .bind(nonempty(&e.reason, 500)?)
                .execute(&mut *a.tx)
                .await?;
            "RECEIPT_EXCLUDED"
        }
        Action::Deliver if status == "Pending" => {
            let d: Delivery = input(body)?;
            r.submit_paper(&d.number).map_err(|_| INVALID)?;
            sqlx::query(
                "INSERT INTO receipt_deliveries(receipt_id,spender,number) VALUES($1,$2,$3)",
            )
            .bind(id)
            .bind(user)
            .bind(r.number())
            .execute(&mut *a.tx)
            .await?;
            "ORIGINAL_DELIVERED"
        }
        Action::Lost if status == "Pending" || status == "Submitted" => {
            let e: Explanation = input(body)?;
            let reason = nonempty(&e.reason, 500)?;
            let details = r.details().map_err(|_| INTERNAL)?;
            let (doc, version) = propose(
                a,
                book,
                x,
                "loss",
                format!("원본 분실 사유서 · {}", r.number()),
                format!(
                    "증빙 번호　{}\n\n결제일　{}　{}　{}\n\n분실 사유\n\n    {reason}",
                    r.number(),
                    details.spent_on,
                    details.vendor,
                    details.amount
                ),
            )
            .await?;
            sqlx::query("INSERT INTO receipt_losses(org_id,term_id,receipt_id,version_id) VALUES($1,$2,$3,$4)")
                .bind(org).bind(term).bind(id).bind(version).execute(&mut *a.tx).await?;
            audit(
                a,
                "LOSS_REPORTED",
                "receipt",
                id,
                None,
                &json!({"version":version}),
            )
            .await?;
            return Ok(doc);
        }
        Action::Confirm | Action::Mismatch if status == "Submitted" => {
            let binder = if matches!(op, Action::Confirm) {
                let s: Storage = input(body)?;
                let location: String = sqlx::query_scalar(
                    "SELECT location FROM binders WHERE org_id=$1 AND term_id=$2 AND id=$3",
                )
                .bind(org)
                .bind(term)
                .bind(s.binder_id)
                .fetch_optional(&mut *a.tx)
                .await?
                .ok_or(MISSING)?;
                r.confirm(book, &a.member, &location).map_err(|_| DENIED)?;
                Some(s.binder_id)
            } else {
                let e: Explanation = input(body)?;
                r.mismatch(book, &a.member, nonempty(&e.reason, 500)?)
                    .map_err(|_| DENIED)?;
                None
            };
            sqlx::query(
                "INSERT INTO receipt_checks(receipt_id,org_id,term_id,reviewer,binder_id,reason)
                VALUES($1,$2,$3,$4,$5,$6)",
            )
            .bind(id)
            .bind(org)
            .bind(term)
            .bind(user)
            .bind(binder)
            .bind(r.reason())
            .execute(&mut *a.tx)
            .await
            .map_err(expenses::conflict)?;
            if binder.is_some() {
                "ORIGINAL_CONFIRMED"
            } else {
                "ORIGINAL_MISMATCH"
            }
        }
        _ => return Err(CONFLICT),
    };
    audit(a, action, "receipt", id, None, &json!({"expense":x.id})).await?;
    Ok(json!({"id":id}))
}

async fn propose(
    a: &mut Actor,
    book: &Delegations,
    x: &Expense,
    kind: &str,
    title: String,
    details: String,
) -> AuthResult<(Value, Uuid)> {
    let id = DocumentId::generate();
    let draft = Draft {
        title,
        body: format!(
            "지출 결의　{}\n\n    {}\n\n{details}",
            x.document_id, x.title
        ),
        department_id: Some(typed(x.department_id)?),
        files: vec![],
    };
    let mut doc = Document::new(id, &a.member, draft)?;
    sqlx::query("INSERT INTO documents(id,org_id,term_id,created_by,kind) VALUES($1,$2,$3,$4,$5)")
        .bind(Uuid::from(id))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(kind)
        .execute(&mut *a.tx)
        .await?;
    let target = doc.submit(book, &a.member, DocumentVersionId::generate())?;
    store::submit(a, id, doc.versions().last().ok_or(INTERNAL)?).await?;
    Ok((documents::receipt(&doc, 1), Uuid::from(target.version)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    actual: String,
    #[serde(default)]
    reason: String,
}

async fn settle(a: &mut Actor, book: &Delegations, x: &Expense, r: Submit) -> AuthResult<Value> {
    x.editable()?;
    let actual = r.actual.parse::<Money>().map_err(|_| INVALID)?;
    let reason = if actual.won() != x.amount || !r.reason.trim().is_empty() {
        nonempty(&r.reason, 500)?
    } else {
        ""
    };
    let (ids,sum,numbers):(Vec<Uuid>,String,String)=sqlx::query_as(
        "SELECT coalesce(array_agg(id ORDER BY id),'{}'),coalesce(sum(amount),0)::text,
        coalesce(string_agg(number,', ' ORDER BY id),'') FROM receipt_state WHERE expense_id=$1 AND status NOT IN ('Mismatch','Excluded')")
        .bind(x.id).fetch_one(&mut *a.tx).await?;
    if ids.is_empty() || sum != actual.won().to_string() {
        return Err(INVALID);
    }
    let mut result = json!({});
    let extra = if actual.won() > x.amount {
        let delta = money(actual.won() - x.amount)?;
        let remaining: i64 =
            sqlx::query_scalar("SELECT allocated-spent-reserved FROM budget_positions WHERE id=$1")
                .bind(x.line_id)
                .fetch_one(&mut *a.tx)
                .await?;
        expenses::sufficient(remaining, delta)?;
        let (doc,version)=propose(a,book,x,"supplement",format!("지출 초과분 추가 결재 · {delta}"),
            format!("결의액　{}\n\n실제 지출　{actual}\n\n초과분　{delta}\n\n증빙 번호　{numbers}\n\n차액 사유\n\n    {reason}",money(x.amount)?)).await?;
        result = doc;
        Some(version)
    } else {
        None
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO settlements(org_id,term_id,expense_id,actual,reason,receipt_ids,supplement)
        VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING id",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(x.id)
    .bind(actual.won())
    .bind(reason)
    .bind(ids)
    .bind(extra)
    .fetch_one(&mut *a.tx)
    .await?;
    result["settlement_id"] = json!(id);
    audit(
        a,
        "SETTLEMENT_SUBMITTED",
        "settlement",
        id,
        None,
        &json!({"expense":x.id,"actual":actual.won(),"supplement":extra}),
    )
    .await?;
    Ok(result)
}

pub(super) async fn check_supplement(a: &mut Actor, doc: &Document) -> AuthResult<()> {
    // The second signature is visible in this transaction. The position already
    // includes the new hold. Reconstruct the balance immediately before it.
    let (line, delta): (Uuid, i64) = sqlx::query_as(
        "SELECT h.line_id,s.actual-h.amount FROM settlement_state s
        JOIN budget_reservations h USING(expense_id) JOIN budget_lines l ON l.id=h.line_id
        WHERE s.supplement=$1 AND s.status='Submitted' FOR NO KEY UPDATE OF l",
    )
    .bind(Uuid::from(reference(doc)?.target.version))
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(CONFLICT)?;
    let remaining: i64 =
        sqlx::query_scalar("SELECT allocated-spent-reserved+$2 FROM budget_positions WHERE id=$1")
            .bind(line)
            .bind(delta)
            .fetch_one(&mut *a.tx)
            .await?;
    expenses::sufficient(remaining, money(delta)?)
}
