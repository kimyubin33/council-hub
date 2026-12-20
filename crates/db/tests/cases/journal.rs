//! These tests exercise the migrated tables, including direct SQL as their owner.
#![allow(clippy::unwrap_used)]
use super::{Result, fixture, rejects};
use core_accounting::{AccountKind, Ledger, Posting, Transaction as Operation, verify_chain};
use core_approval::Delegations;
use core_types::{
    AccountId, DepartmentId, JournalEntryId, JournalLineId, Member, Money, OrgId, Role, TermId,
    UserId,
};
use sqlx::{Connection, PgConnection, Postgres, Row, Transaction};
use time::{Date, Month};
use uuid::Uuid;

const ACCOUNTS: &str = "
    INSERT INTO accounts(org_id,code,name,kind)
    SELECT o.id, a.code, a.name, a.kind FROM orgs o CROSS JOIN (VALUES
        ('1010','보통예금','asset'), ('4010','학생회비','income')
    ) a(code,name,kind);
    CREATE VIEW journal_sample AS
        SELECT o.id AS org_id,o.name AS org,u.id AS actor,b.id AS bank,f.id AS fees
        FROM orgs o JOIN users u ON u.org_id=o.id AND u.name='1'
        JOIN accounts b ON b.org_id=o.id AND b.code='1010'
        JOIN accounts f ON f.org_id=o.id AND f.code='4010';";

// Direct SQL fixtures use fixed digest-sized bytes. A separate integration
// test below persists real canonical hashes from core-accounting.
const HEADER: &str = "
    INSERT INTO journal_entries(org_id,entry_date,description,created_by,hash)
    SELECT org_id,'2026-12-01','회비',actor,sha256('fixture') FROM journal_sample WHERE org='A';";
const PAIR: &str = "
    INSERT INTO journal_lines(entry_id,account_id,debit,credit)
    SELECT e.id,v.account,v.dr,v.cr FROM journal_entries e JOIN journal_sample s USING(org_id)
    CROSS JOIN LATERAL (VALUES (bank,100,0),(fees,0,100)) v(account,dr,cr)
    WHERE s.org='A' AND e.seq=(SELECT max(seq) FROM journal_entries WHERE org_id=s.org_id);";
const CLOSE: &str = "
    INSERT INTO period_closings(org_id,month_start,created_by)
    SELECT org_id,'2026-12-01',actor FROM journal_sample WHERE org='A';";

async fn setup() -> Result<Transaction<'static, Postgres>> {
    let mut tx = fixture().await?;
    sqlx::raw_sql(ACCOUNTS).execute(&mut *tx).await?;
    Ok(tx)
}

async fn flush(conn: &mut PgConnection) -> Result {
    sqlx::raw_sql("SET CONSTRAINTS ALL IMMEDIATE; SET CONSTRAINTS ALL DEFERRED;")
        .execute(conn)
        .await?;
    Ok(())
}

async fn rejected_at_check(conn: &mut PgConnection, statement: &str, constraint: &str) -> Result {
    let mut savepoint = conn.begin().await?;
    // All INSERTs must succeed before forcing the deferred check.
    sqlx::raw_sql(statement).execute(&mut *savepoint).await?;
    let err = sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut *savepoint)
        .await
        .err()
        .ok_or("invalid journal unexpectedly accepted")?;
    let db = err.as_database_error().ok_or("expected a database error")?;
    assert_eq!(db.code().as_deref(), Some("23514"));
    assert_eq!(db.constraint(), Some(constraint));
    savepoint.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn owner_cannot_edit_delete_or_truncate_any_journal_history() -> Result {
    let mut tx = setup().await?;
    sqlx::raw_sql(&format!("{HEADER}{PAIR}{CLOSE}"))
        .execute(&mut *tx)
        .await?;
    flush(&mut tx).await?;
    for sql in [
        "UPDATE journal_entries SET description='changed'",
        "DELETE FROM journal_entries",
        "UPDATE journal_lines SET debit=debit+1 WHERE debit>0",
        "DELETE FROM journal_lines",
        "UPDATE period_closings SET month_start='2026-11-01'",
        "DELETE FROM period_closings",
        "TRUNCATE journal_entries, journal_lines",
        "TRUNCATE journal_lines",
        "TRUNCATE period_closings, closing_archives",
        "TRUNCATE closing_archives",
        "TRUNCATE closing_requests, period_closings, closing_archives",
        "UPDATE closing_requests SET advance_reason='changed'",
        "DELETE FROM closing_requests",
        "UPDATE closing_archives SET payload='changed'",
        "DELETE FROM closing_archives",
    ] {
        rejects(&mut tx, sql, "42501").await?;
    }
    rejects(&mut tx, "TRUNCATE period_closings", "0A000").await?;
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM journal_entries),(SELECT count(*) FROM journal_lines),
         (SELECT count(*) FROM period_closings)",
    )
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(counts, (1, 2, 1));
    assert!(!db::journal::runtime_role_ok(&mut *tx).await?);
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn every_entry_needs_nonempty_balanced_lines_even_after_an_early_check() -> Result {
    let mut tx = setup().await?;
    rejected_at_check(&mut tx, HEADER, "journal_balance").await?;
    rejected_at_check(
        &mut tx,
        &format!("{HEADER}{}", PAIR.replace("fees,0,100", "fees,0,99")),
        "journal_balance",
    )
    .await?;
    let oversize = PAIR.replace("100", "9223372036854775807");
    rejected_at_check(
        &mut tx,
        &format!("{HEADER}{oversize}{PAIR}"),
        "journal_balance",
    )
    .await?;
    sqlx::raw_sql(HEADER).execute(&mut *tx).await?;
    for values in ["0,0", "1,1", "-1,0", "0,-1"] {
        rejects(
            &mut tx,
            &format!(
            "INSERT INTO journal_lines(entry_id,account_id,debit,credit)
             SELECT e.id,s.bank,{values} FROM journal_entries e JOIN journal_sample s USING(org_id)"
        ),
            "23514",
        )
        .await?;
    }
    let split = PAIR.replace("(fees,0,100)", "(fees,0,30),(fees,0,70)");
    sqlx::raw_sql(&split).execute(&mut *tx).await?;
    flush(&mut tx).await?;
    rejected_at_check(
        &mut tx,
        "INSERT INTO journal_lines(entry_id,account_id,debit)
         SELECT e.id,s.bank,1 FROM journal_entries e JOIN journal_sample s USING(org_id)",
        "journal_balance",
    )
    .await?;
    let seq: i64 = sqlx::query_scalar("SELECT seq FROM journal_entries")
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(seq, 1);
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn closing_locks_the_entire_seoul_month_and_seals_only_the_current_head() -> Result {
    let mut tx = setup().await?;
    sqlx::raw_sql(&format!("{HEADER}{PAIR}"))
        .execute(&mut *tx)
        .await?;
    rejects(
        &mut tx,
        &CLOSE
            .replace("created_by)", "created_by,seal_seq)")
            .replace("actor FROM", "actor,0 FROM"),
        "23514",
    )
    .await?;
    sqlx::query(CLOSE).execute(&mut *tx).await?;
    let sealed:bool = sqlx::query_scalar(
        "SELECT seal_seq=1 AND seal_hash=hash FROM period_closings JOIN journal_entries USING(org_id)"
    ).fetch_one(&mut *tx).await?;
    assert!(sealed);
    for d in ["2026-12-01", "2026-12-15", "2026-12-31"] {
        rejects(&mut tx, &HEADER.replace("2026-12-01", d), "23514").await?;
    }
    rejects(&mut tx, PAIR, "23514").await?;
    for d in ["2026-11-30", "2027-01-01"] {
        sqlx::raw_sql(&format!("{}{PAIR}", HEADER.replace("2026-12-01", d)))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::raw_sql(&format!("{HEADER}{PAIR}").replace("org='A'", "org='B'"))
        .execute(&mut *tx)
        .await?;
    flush(&mut tx).await?;
    let sequence: Vec<i64> = sqlx::query_scalar(
        "SELECT seq FROM journal_entries e JOIN orgs o ON o.id=e.org_id ORDER BY o.name,seq",
    )
    .fetch_all(&mut *tx)
    .await?;
    assert_eq!(sequence, [1, 2, 3, 1]);
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn direct_sql_cannot_skip_numbers_mix_organizations_or_fake_a_reversal() -> Result {
    let mut tx = setup().await?;
    for invalid in [
        HEADER
            .replace("created_by,hash", "created_by,hash,seq")
            .replace("') FROM", "'),5 FROM"),
        HEADER
            .replace("created_by,hash", "created_by,hash,prev_hash")
            .replace("') FROM", "'),sha256('wrong') FROM"),
        HEADER.replace("sha256('fixture')", "'x'::bytea"),
    ] {
        rejects(&mut tx, &invalid, "23514").await?;
    }
    sqlx::raw_sql(HEADER).execute(&mut *tx).await?;
    rejects(
        &mut tx,
        "INSERT INTO journal_lines(entry_id,account_id,debit)
        SELECT e.id,s.bank,100 FROM journal_entries e CROSS JOIN journal_sample s WHERE s.org='B'",
        "23503",
    )
    .await?;
    sqlx::raw_sql(PAIR).execute(&mut *tx).await?;
    flush(&mut tx).await?;
    let reversal = "INSERT INTO journal_entries(org_id,entry_date,description,created_by,hash,reverses_entry_id)
        SELECT org_id,'2026-12-02','취소',created_by,sha256('refund'),id FROM journal_entries WHERE seq=1;";
    rejected_at_check(
        &mut tx,
        &format!("{reversal}{PAIR}"),
        "journal_reversal_lines",
    )
    .await?;
    let inverse = PAIR.replace("v.dr,v.cr", "v.cr,v.dr");
    sqlx::raw_sql(&format!("{reversal}{inverse}"))
        .execute(&mut *tx)
        .await?;
    flush(&mut tx).await?;
    rejects(&mut tx, reversal, "23505").await?;
    rejects(&mut tx, &reversal.replace("seq=1", "seq=2"), "23514").await?;
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn persisted_hashes_match_the_canonical_ledger_and_locate_the_first_changed_entry() -> Result
{
    use core_accounting::{
        ApprovalRef, Details, Original, Receipt, Resolution, Settlement, Upload,
    };
    use core_approval::{Decision, Document, Draft};
    use core_types::{
        BudgetLineId, DocumentId, DocumentVersionId, ExpenseId, FileVersionId, ReceiptId,
    };
    let mut tx = setup().await?;
    let row = sqlx::query(
        "SELECT s.*, c.term_id,c.dept_id FROM journal_sample s
        JOIN current_a c ON c.user_id=s.actor",
    )
    .fetch_one(&mut *tx)
    .await?;
    let org = OrgId::try_from(row.try_get::<Uuid, _>("org_id")?)?;
    let term = TermId::try_from(row.try_get::<Uuid, _>("term_id")?)?;
    let dept = DepartmentId::try_from(row.try_get::<Uuid, _>("dept_id")?)?;
    let cashier = Member {
        org_id: org,
        term_id: term,
        user_id: UserId::try_from(row.try_get::<Uuid, _>("actor")?)?,
        role: Role::Treasurer,
        department_id: Some(dept),
        archived: false,
    };
    let member = |role, department_id| Member {
        user_id: UserId::generate(),
        role,
        department_id,
        ..cashier
    };
    let lead = member(Role::DeptLead, Some(dept));
    let president = member(Role::President, None);
    let vice = member(Role::VicePresident, None);
    let mut book = Delegations::new(org, term, 1_798_617_600);
    book.replace_roster(&[cashier, lead, president, vice])
        .unwrap();
    let date = Date::from_calendar_date(2026, Month::December, 1)?;
    let bank = AccountId::try_from(row.try_get::<Uuid, _>("bank")?)?;
    let fees = AccountId::try_from(row.try_get::<Uuid, _>("fees")?)?;
    let cost = AccountId::try_from(
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO accounts(org_id,code,name,kind) SELECT org_id,'5010','행사비','expense'
         FROM journal_sample WHERE org='A' RETURNING id",
        )
        .fetch_one(&mut *tx)
        .await?,
    )?;
    let mut ledger = Ledger::new(org);
    ledger.register_account(bank, AccountKind::Asset).unwrap();
    ledger.register_account(fees, AccountKind::Income).unwrap();
    ledger.register_account(cost, AccountKind::Expense).unwrap();
    let line = BudgetLineId::generate();
    // Persist an approved allocation matching the canonical in-memory ledger.
    sqlx::raw_sql("
        UPDATE terms SET starts_on=current_date-2,ends_on=current_date+2
         WHERE id IN (SELECT term_id FROM current_a);
        INSERT INTO memberships(org_id,term_id,user_id,department_id,role)
        SELECT org_id,term_id,user_id,CASE WHEN member IN ('1','4','5') THEN dept_id END,
           CASE member WHEN '4' THEN 'DEPT_LEAD' WHEN '2' THEN 'PRESIDENT' WHEN '3' THEN 'VICE_PRESIDENT' ELSE 'TREASURER' END
        FROM current_a WHERE member IN ('1','2','3','4','5');
        INSERT INTO binders(org_id,term_id,semester,volume,location)
        SELECT org_id,term_id,2,1,'시험 증빙철' FROM current_a WHERE member='1';
        INSERT INTO documents(id,org_id,term_id,created_by,kind)
        SELECT uuidv7(),org_id,term_id,user_id,'budget' FROM current_a WHERE member='1';
        INSERT INTO document_versions(id,org_id,term_id,document_id,number,author_role,department_id,title,body,created_by)
        SELECT uuidv7(),d.org_id,d.term_id,d.id,1,'TREASURER',c.dept_id,'예산안','체육대회 300,000원',c.user_id
        FROM documents d JOIN current_a c ON d.created_by=c.user_id;
        INSERT INTO approval_rounds(org_id,term_id,version_id,round,department_id,requested_at)
        SELECT org_id,term_id,id,1,department_id,0 FROM document_versions;
        INSERT INTO budget_proposals(version_id,org_id,term_id,semester,base_revision,reason)
        SELECT id,org_id,term_id,2,0,'체육대회' FROM document_versions;
    ").execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO budget_lines(id,org_id,term_id,semester,department_id,name)
                 VALUES ($1,$2,$3,2,$4,'체육대회')",
    )
    .bind(Uuid::from(line))
    .bind(Uuid::from(org))
    .bind(Uuid::from(term))
    .bind(Uuid::from(dept))
    .execute(&mut *tx)
    .await?;
    sqlx::raw_sql("
        INSERT INTO budget_changes(org_id,term_id,semester,version_id,line_id,previous,proposed)
        SELECT l.org_id,l.term_id,2,p.version_id,l.id,0,300000 FROM budget_lines l CROSS JOIN budget_proposals p;
        INSERT INTO approval_steps(org_id,term_id,version_id,round,position,kind,decision,reviewer,decided_at)
        SELECT p.org_id,p.term_id,p.version_id,1,CASE WHEN member='2' THEN 1 ELSE 2 END,
           CASE WHEN member='2' THEN 'President' ELSE 'VicePresident' END,'Approved',user_id,now()
        FROM budget_proposals p CROSS JOIN current_a WHERE member IN ('2','3');
        INSERT INTO budgets(org_id,term_id,semester,revision,version_id)
        SELECT org_id,term_id,2,1,version_id FROM budget_proposals;
    ").execute(&mut *tx).await?;
    ledger
        .register_budget(line, term, dept, Money::new(300_000)?)
        .unwrap();
    let actual = Money::new(10_000)?;
    for i in 1..=120 {
        let posting = |book| Posting {
            actor: &cashier,
            book,
            date,
            description: "회계 표본 \"검증\"",
            id: JournalEntryId::generate(),
            line_ids: vec![JournalLineId::generate(), JournalLineId::generate()],
        };
        let record = if i % 5 != 0 {
            ledger
                .post(
                    posting(&book),
                    Operation::Income {
                        source: fees,
                        deposit: bank,
                        amount: Money::new(i * 101 + 1)?,
                    },
                )
                .unwrap()
        } else {
            let expense = ExpenseId::generate();
            let mut doc = Document::new(
                DocumentId::generate(),
                &lead,
                Draft {
                    title: "체육대회".into(),
                    body: "생수 10,000원".into(),
                    department_id: Some(dept),
                    ..Draft::default()
                },
            )
            .unwrap();
            let target = doc
                .submit(&book, &lead, DocumentVersionId::generate())
                .unwrap();
            for officer in [president, vice] {
                doc.decide(&mut book, &officer, target, false, Decision::Approve)
                    .unwrap();
            }
            let approval = ApprovalRef {
                document: doc.id(),
                target,
            };
            // Mirror the approved request and its reservation before persisting
            // the journal entry. The database verifies both signatures.
            sqlx::query(
                "INSERT INTO documents(id,org_id,term_id,created_by,kind)
                SELECT $1,org_id,term_id,user_id,'expense' FROM current_a WHERE member='4'",
            )
            .bind(Uuid::from(doc.id()))
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO document_versions(id,org_id,term_id,document_id,number,author_role,department_id,title,body,created_by)
                SELECT $1,org_id,term_id,$2,1,'DEPT_LEAD',dept_id,'체육대회','생수',user_id FROM current_a WHERE member='4'")
                .bind(Uuid::from(target.version)).bind(Uuid::from(doc.id())).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO approval_rounds(org_id,term_id,version_id,round,department_id,requested_at)
                SELECT org_id,term_id,$1,1,dept_id,0 FROM current_a WHERE member='1'")
                .bind(Uuid::from(target.version)).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO approval_steps(org_id,term_id,version_id,round,position,kind,decision,reviewer,decided_at)
                SELECT org_id,term_id,$1,1,CASE WHEN member='2' THEN 1 ELSE 2 END,
                CASE WHEN member='2' THEN 'President' ELSE 'VicePresident' END,'Approved',user_id,now()
                FROM current_a WHERE member IN ('2','3')")
                .bind(Uuid::from(target.version)).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO expense_requests(id,org_id,term_id,version_id,department_id,line_id,amount,payment,purpose,planned_on,disclosure,items)
                SELECT $1,org_id,term_id,$2,dept_id,$3,10000,'card','생수','2026-12-01','없음',$4
                FROM current_a WHERE member='1'")
                .bind(Uuid::from(expense)).bind(Uuid::from(target.version)).bind(Uuid::from(line))
                .bind(serde_json::json!([{"name":"생수","unit_price":"1000","quantity":10,"vendor":"학생 매점"}]))
                .execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO budget_reservations(expense_id,org_id,line_id,amount)
                SELECT id,org_id,line_id,amount FROM expense_requests WHERE id=$1",
            )
            .bind(Uuid::from(expense))
            .execute(&mut *tx)
            .await?;
            ledger
                .reserve(line, Resolution { expense, approval }, &doc, actual)
                .unwrap();
            let mut receipt = Receipt::capture(
                Upload {
                    id: ReceiptId::generate(),
                    expense,
                    file: FileVersionId::generate(),
                    spender: lead.user_id,
                    serial: u32::try_from(i)?,
                    captured_on: date,
                    kind: Original::Electronic,
                },
                &lead,
                &i.to_be_bytes(),
            )
            .unwrap();
            receipt
                .verify_details(Details {
                    spent_on: date,
                    vendor: "학생 매점".into(),
                    amount: actual,
                })
                .unwrap();
            receipt.submit_paper(&receipt.number()).unwrap();
            receipt.confirm(&book, &cashier, "시험 증빙철").unwrap();
            sqlx::query("INSERT INTO receipts(id,org_id,term_id,expense_id,spender,captured_on,serial,number,
                electronic,file_id,filename,original,digest,spent_on,vendor,amount,late,duplicate)
                SELECT $1,org_id,term_id,$2,user_id,'2026-12-01',$3,$4,true,$5,'sample.pdf',$6,sha256($6),
                       '2026-12-01','학생 매점',10000,false,false FROM current_a WHERE member='4'")
                .bind(Uuid::from(receipt.id())).bind(Uuid::from(expense)).bind(i32::try_from(i)?)
                .bind(receipt.number()).bind(Uuid::from(receipt.file())).bind(i.to_be_bytes().as_slice())
                .execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO receipt_deliveries(receipt_id,spender,number)
                SELECT id,spender,number FROM receipts WHERE id=$1",
            )
            .bind(Uuid::from(receipt.id()))
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO receipt_checks(receipt_id,org_id,term_id,reviewer,binder_id)
                SELECT $1,c.org_id,c.term_id,c.user_id,b.id FROM current_a c JOIN binders b USING(term_id) WHERE member=$2")
                .bind(Uuid::from(receipt.id())).bind(if i%10==0{"1"}else{"5"}).execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO settlements(org_id,term_id,expense_id,actual,reason,receipt_ids)
                SELECT org_id,term_id,expense_id,amount,'',ARRAY[id] FROM receipts WHERE id=$1",
            )
            .bind(Uuid::from(receipt.id()))
            .execute(&mut *tx)
            .await?;
            ledger
                .post(
                    posting(&book),
                    Operation::Expense {
                        settlement: Settlement {
                            expense,
                            actual,
                            receipts: &[receipt],
                        },
                        document: &doc,
                        costs: &[(cost, actual)],
                        paid_from: bank,
                        variance_reason: "",
                    },
                )
                .unwrap()
        };
        db::journal::append(&mut tx, record).await?;
    }
    flush(&mut tx).await?;
    sqlx::query("SET LOCAL TIME ZONE 'Asia/Seoul'")
        .execute(&mut *tx)
        .await?;
    let seal = ledger.verify(None).unwrap();
    let read = db::journal::load(&mut tx, org).await?;
    assert_eq!(verify_chain(org, &read, Some(seal)), Ok(seal));
    assert_eq!(read.len(), 120);
    let totals: (i64, i64, i64) = sqlx::query_as(
        "SELECT sum(credit-debit) FILTER (WHERE kind='income')::bigint,
                sum(debit-credit) FILTER (WHERE kind='expense')::bigint,
                sum(debit-credit) FILTER (WHERE kind='asset')::bigint
         FROM journal_lines l JOIN accounts a ON a.id=l.account_id WHERE l.org_id=$1",
    )
    .bind(Uuid::from(org))
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(totals, (581_856, 240_000, 341_856));
    assert_eq!(ledger.balance_at(bank, date), i128::from(totals.2));
    let mut altered = read[0].clone();
    altered.description.push('!');
    assert!(db::journal::append(&mut tx, &altered).await.is_err());
    // Only this private test schema is altered. Roll back the entire fixture.
    sqlx::raw_sql(
        "ALTER TABLE journal_entries DISABLE TRIGGER journal_entries_immutable;
        UPDATE journal_entries SET description='손상된 사본' WHERE seq=75;
        ALTER TABLE journal_entries ENABLE TRIGGER journal_entries_immutable;",
    )
    .execute(&mut *tx)
    .await?;
    let damaged = db::journal::load(&mut tx, org).await?;
    assert_eq!(verify_chain(org, &damaged, Some(seal)).unwrap_err().seq, 75);
    tx.rollback().await?;
    Ok(())
}

async fn exercise_commits(first: &mut PgConnection, second: &mut PgConnection) -> Result {
    db::MIGRATOR.run(&mut *first).await?;
    sqlx::raw_sql(
        "INSERT INTO orgs(name) VALUES ('A'),('B');
         INSERT INTO users(org_id,name,email,password_hash)
            SELECT id,'1','user@example.test','$argon2id$fixture' FROM orgs;",
    )
    .execute(&mut *first)
    .await?;
    sqlx::raw_sql(ACCOUNTS).execute(&mut *first).await?;
    let valid = format!("{HEADER}{PAIR}");
    let mut invalid = first.begin().await?;
    sqlx::raw_sql(&valid.replace("fees,0,100", "fees,0,99"))
        .execute(&mut *invalid)
        .await?;
    let error = invalid
        .commit()
        .await
        .err()
        .ok_or("expected a commit rejection")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.constraint()),
        Some("journal_balance")
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM journal_entries")
        .fetch_one(&mut *second)
        .await?;
    assert_eq!(count, 0);
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(&mut *second)
        .await?;
    assert_eq!(events, 0);

    // Hold A's first insert open while B can independently use sequence 1.
    let mut writer = first.begin().await?;
    sqlx::raw_sql(&valid).execute(&mut *writer).await?;
    sqlx::query("SET lock_timeout='300ms'")
        .execute(&mut *second)
        .await?;
    sqlx::raw_sql(&valid.replace("org='A'", "org='B'"))
        .execute(&mut *second)
        .await?;
    rejects(second, HEADER, "55P03").await?;
    rejects(second, CLOSE, "55P03").await?;
    writer.commit().await?;

    // A balanced pair in a later transaction would change the original hash.
    rejects(second, PAIR, "42501").await?;
    sqlx::raw_sql(&valid.replace("sha256('fixture')", "sha256('second')"))
        .execute(&mut *second)
        .await?;
    let sequence: Vec<(String, i64, bool)> = sqlx::query_as(
        "SELECT o.name,e.seq,prev_hash=coalesce(lag(hash) OVER
            (PARTITION BY org_id ORDER BY seq),decode(repeat('00',32),'hex'))
         FROM journal_entries e JOIN orgs o ON o.id=e.org_id ORDER BY o.name,e.seq",
    )
    .fetch_all(&mut *second)
    .await?;
    assert_eq!(
        sequence,
        [
            ("A".into(), 1, true),
            ("A".into(), 2, true),
            ("B".into(), 1, true)
        ]
    );

    let mut closing = first.begin().await?;
    sqlx::query(CLOSE).execute(&mut *closing).await?;
    rejects(second, HEADER, "55P03").await?;
    closing.commit().await?;
    rejects(second, HEADER, "23514").await?;
    let events: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log a JOIN orgs o ON o.id=a.org_id WHERE o.name='A' ORDER BY seq",
    )
    .fetch_all(&mut *second)
    .await?;
    assert_eq!(events, ["JOURNAL_POST", "JOURNAL_POST", "PERIOD_CLOSE"]);
    let errors: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_chain_errors")
        .fetch_one(&mut *second)
        .await?;
    assert_eq!(errors, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn real_commits_serialize_posting_and_closing_per_organization() -> Result {
    // Unlike the rollback fixtures, this test needs two independent connections.
    let url = std::env::var("TEST_DATABASE_URL")?;
    let mut first = PgConnection::connect(&url).await?;
    let mut second = PgConnection::connect(&url).await?;
    let schema = format!("journal_{}", Uuid::now_v7().simple());
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(&mut first)
        .await?;
    let search = format!("SET search_path TO {schema}");
    sqlx::query(&search).execute(&mut first).await?;
    sqlx::query(&search).execute(&mut second).await?;
    let result = exercise_commits(&mut first, &mut second).await;
    second.close().await?;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&mut first)
        .await?;
    result
}
