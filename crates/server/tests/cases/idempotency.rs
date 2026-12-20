//! Concurrent requests through the real HTTP router and PostgreSQL transactions.
use super::*;
use futures_util::future::join_all;
use tokio::{
    sync::Barrier,
    time::{Duration, timeout},
};

async fn ten_posts(
    f: &Fixture,
    uri: &str,
    tokens: [&str; 2],
    body: &Value,
    key: &str,
) -> Result<Value> {
    const COPIES: usize = 10;
    let start = &Barrier::new(COPIES);
    let requests = (0..COPIES).map(|n| async move {
        start.wait().await;
        f.change(
            "POST",
            uri,
            tokens[n % tokens.len()],
            body.clone(),
            key,
            200,
        )
        .await
    });
    let replies = timeout(Duration::from_secs(60), join_all(requests)).await?;
    assert_eq!(replies.len(), COPIES);
    assert!(replies.iter().all(|reply| reply == &replies[0]));
    Ok(replies[0].clone())
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn ten_retries_per_stage_submit_reserve_and_post_only_once() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let second = f.sign_in(PLANNING).await;
    assert!(c.lead != second);
    let cash = f.sign_in(TREASURER).await;
    let body = c.request();
    let doc = ten_posts(f, &c.path, [&c.lead, &second], &body, "submit").await?;
    let list = f.get(&c.lead, &c.path, 200).await;
    assert_eq!(list["requests"].as_array().unwrap().len(), 1);
    assert_eq!(list["requests"][0]["id"], doc["expense_id"]);
    assert_eq!(list["requests"][0]["status"], "InReview");
    assert_eq!(c.reserved().await, "0");

    // Identical key and vote, different voters. Neither can stand in for the other.
    let uri = approve(&doc);
    let vote = vote(&doc);
    f.change("POST", &uri, &c.vice, vote.clone(), "sign", 200)
        .await;
    assert_eq!(c.reserved().await, "0");
    let approved = ten_posts(f, &uri, [&c.chair; 2], &vote, "sign").await?;
    assert_eq!(approved["status"], "Approved");
    assert_eq!(c.reserved().await, "60000");
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["lines"][0]["remaining"],
        "40000"
    );

    // A failed attempt must not consume the key. No ledger has been opened yet.
    let x = format!("expenses/{}", text(&doc["expense_id"]));
    prepare_settlement(&c, &cash, &x).await;
    let finalize = format!("{x}/finalize");
    f.change("POST", &finalize, &cash, json!({}), "post", 409)
        .await;
    c.open_ledger(&cash).await;
    let result = ten_posts(f, &finalize, [&cash; 2], &json!({}), "post").await?;
    assert_eq!(result["seq"], 1);
    assert_eq!(c.reserved().await, "0");
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["lines"][0]["remaining"],
        "45000"
    );
    let ledger = f.get(&c.other, &f.collection("ledger"), 200).await;
    assert_eq!(ledger["rows"].as_array().unwrap().len(), 1);
    assert_eq!(ledger["rows"][0]["id"], result["entry_id"]);
    assert_eq!(ledger["rows"][0]["expense"], "55000");
    let verify = f.get(&cash, &f.collection("ledger/verify"), 200).await;
    assert_eq!(verify["ok"], true);
    assert_eq!(verify["count"], "1");

    // A lost response can still be recovered after the budget and status changed.
    assert_eq!(
        f.change("POST", &c.path, &second, body, "submit", 200)
            .await,
        doc
    );
    let counts: (i64,i64,i64,i64,i64,i64,i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM expense_requests),
                (SELECT count(*) FROM budget_reservations),
                (SELECT count(*) FROM journal_entries),
                (SELECT count(*) FROM approval_requests WHERE request_key IN ('submit','sign','post')),
                count(*) FILTER(WHERE action='EXPENSE_SUBMITTED'),
                count(*) FILTER(WHERE action='EXPENSE_RESERVED'),
                count(*) FILTER(WHERE action='SETTLEMENT_POSTED')
         FROM audit_log"
    ).fetch_one(&f.pool).await?;
    assert_eq!(counts, (1, 1, 1, 4, 1, 1, 1));
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn same_key_different_content_has_one_winner_and_checks_identity_on_replay() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let second = f.sign_in(PLANNING).await;
    let key = "competing-submissions";
    let original = c.request();
    let mut changed = original.clone();
    changed["items"][0]["quantity"] = json!(50);
    changed["total"] = json!("50000");
    let (a, b) = tokio::join!(
        f.send_with_key("POST", &c.path, &c.lead, original.clone(), Some(key)),
        f.send_with_key("POST", &c.path, &second, changed.clone(), Some(key)),
    );
    let (winner, loser, receipt) = match (a.0, b.0) {
        (200, 409) => (original, changed, a.1),
        (409, 200) => (changed, original, b.1),
        pair => panic!("unexpected statuses {pair:?}"),
    };
    f.change("POST", &c.path, &second, loser, key, 409).await;
    f.change(
        "POST",
        &f.collection("documents"),
        &c.lead,
        winner.clone(),
        key,
        409,
    )
    .await;
    f.change("POST", &c.path, &c.other, winner.clone(), key, 403)
        .await;
    f.request("POST", "auth/logout", &second, Value::Null, 200)
        .await;
    f.change("POST", &c.path, &second, winner.clone(), key, 401)
        .await;
    assert_eq!(
        f.change("POST", &c.path, &c.lead, winner.clone(), key, 200)
            .await,
        receipt
    );
    let list = f.get(&c.lead, &c.path, 200).await;
    assert_eq!(list["requests"].as_array().unwrap().len(), 1);
    assert_eq!(list["requests"][0]["amount"], winner["total"]);
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn failure_saving_response_rolls_back_the_entire_submission() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    // The added constraint belongs only to this disposable test schema.
    sqlx::query("ALTER TABLE approval_requests ADD CONSTRAINT reject_receipt CHECK(request_key <> 'rollback')")
        .execute(&f.pool).await?;
    f.change("POST", &c.path, &c.lead, c.request(), "rollback", 400)
        .await;
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM documents WHERE kind='expense'),
                (SELECT count(*) FROM expense_requests),
                (SELECT count(*) FROM audit_log WHERE action='EXPENSE_SUBMITTED')",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(counts, (0, 0, 0));
    sqlx::query("ALTER TABLE approval_requests DROP CONSTRAINT reject_receipt")
        .execute(&f.pool)
        .await?;
    let doc = f
        .change("POST", &c.path, &c.lead, c.request(), "rollback", 200)
        .await;
    assert_eq!(
        doc,
        f.change("POST", &c.path, &c.lead, c.request(), "rollback", 200)
            .await
    );
    c.f.finish().await
}
