//! The Android business flow against the real HTTP router and a fresh database.
//! Only FCM delivery and camera input are fixtures. OS prompts are tested on-device.
use super::*;
use crate::approval::notifications::Phone;
use server::push;

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_walkthrough_preserves_real_approval_and_receipt_gates() -> Result {
    let mut f = Fixture::empty().await?;
    f.seed = server::seed_expenses_dev(&f.pool, TotpKey::from_hex(&"9f".repeat(32))?)
        .await
        .unwrap();
    assert!(matches!(
        server::seed_expenses_dev(&f.pool, TotpKey::from_hex(&"9f".repeat(32))?).await,
        Err(server::HttpError(core_types::ErrorCode::Conflict))
    ));
    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions WHERE revoked_at IS NULL")
            .fetch_one(&f.pool)
            .await?;
    assert_eq!(sessions, 0);
    let lead = f.sign_in(PLANNING).await;
    let sample = &f.seed["samples"]["expenses"];
    let data = f.get(&lead, &f.collection("expenses"), 200).await;
    assert_eq!(data["lines"][0]["remaining"], "90000");
    let rows = data["requests"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let approved = rows.iter().find(|r| r["id"] == sample["approved"]).unwrap();
    let pending = rows.iter().find(|r| r["id"] == sample["pending"]).unwrap();
    assert_eq!(approved["status"], "Approved");
    assert_eq!(approved["amount"], "60000");
    assert_eq!(approved["planned_on"], sample["day"]);
    assert_eq!(pending["status"], "InReview");
    assert_eq!(pending["amount"], "70000");
    let outstanding: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM approval_steps
        WHERE version_id=$1 AND decision='Pending'",
    )
    .bind(text(&pending["version"]).parse::<Uuid>()?)
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(outstanding, 2);
    let path = format!("expenses/{}/receipts", text(&approved["id"]));
    let body = json!({"file":{"name":"photo.png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="},
        "electronic":false,"verified":true,"sharp":true,"all_corners":true,
        "vendor":"TESTMART","spent_on":sample["day"],"amount":"60000"});
    let saved = f.post(&path, &lead, body.clone(), 200).await;
    assert!(!text(&saved["number"]).is_empty());
    let pending_path = format!("expenses/{}/receipts", text(&pending["id"]));
    f.post(&pending_path, &lead, body, 404).await;
    f.finish().await
}

async fn register(f: &Fixture, token: &str, device: &str) -> Uuid {
    let result = f
        .request(
            "PUT",
            &f.collection("push-device"),
            token,
            json!({"token":format!("virtual-device-{device}-android")}),
            200,
        )
        .await;
    assert_eq!(result["enabled"], true);
    serde_json::from_value(result["binding"].clone()).unwrap()
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn android_approval_to_original_receipt() -> Result {
    // The fixture logs in each member (including TOTP) and approves a budget.
    let mut c = Case::new().await?;
    c.f.app = c.f.app.clone().layer(axum::Extension(push::Enabled));
    let f = &c.f;
    let phone = Phone::accepting();
    let chair = register(f, &c.chair, "chair").await;
    let lead = register(f, &c.lead, "lead").await;
    assert_ne!(chair, lead);
    push::sweep(&f.pool, &phone).await.unwrap();
    phone.received(); // Clear any notifications from initial budget approval.

    let doc = f.post(&c.path, &c.lead, c.request(), 200).await;
    push::sweep(&f.pool, &phone).await.unwrap();
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(phone.received(), vec![chair]);
    let inbox = f.inbox(&c.chair).await;
    let notice = &inbox["notifications"][0];
    assert_eq!(notice["document_id"], doc["id"]);
    assert_eq!(notice["kind"], "requested");
    let detail = format!("documents/{}", text(&notice["document_id"]));
    let current = f.get(&c.chair, &detail, 200).await;
    assert_eq!(current["target"], doc["target"]);
    assert_eq!(current["status"], "InReview");
    assert_eq!(current["expense"]["amount"], "60000");
    f.post(&approve(&doc), &c.lead, vote(&doc), 403).await;
    let first = f.post(&approve(&doc), &c.chair, vote(&current), 200).await;
    assert_eq!(first["status"], "InReview");
    assert_eq!(c.reserved().await, "0");
    let final_vote = f.post(&approve(&doc), &c.vice, vote(&doc), 200).await;
    assert_eq!(final_vote["status"], "Approved");
    assert_eq!(c.reserved().await, "60000");
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(phone.received(), vec![lead]);

    let list = f.get(&c.lead, &c.path, 200).await;
    assert_eq!(list["can_submit"], true);
    let selected = &list["requests"][0];
    assert_eq!(selected["mine"], true);
    assert_eq!(selected["status"], "Approved");
    assert_eq!(selected["id"], doc["expense_id"]);
    let url = format!("expenses/{}/receipts", text(&selected["id"]));
    let before = f.get(&c.lead, &url, 200).await;
    assert_eq!(before["can_submit"], true);
    assert_eq!(before["status"], Value::Null);
    // Minimal PNG for the non-electronic upload path. No actual purchase data.
    let original = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let body = json!({"file":{"name":"receipt.png","data":original},"electronic":false,"verified":true,
        "sharp":true,"all_corners":true,"vendor":"시험 매점","spent_on":"2026-05-20","amount":"60000"});
    f.post(&url, &c.other, body.clone(), 403).await;
    let receipt = f
        .change("POST", &url, &c.lead, body.clone(), "phone-receipt", 200)
        .await;
    let replay = f
        .change("POST", &url, &c.lead, body, "phone-receipt", 200)
        .await;
    assert_eq!(receipt, replay);
    assert!(!text(&receipt["number"]).is_empty());
    let saved = f.get(&c.lead, &url, 200).await;
    assert_eq!(saved["receipts"].as_array().unwrap().len(), 1);
    assert_eq!(saved["receipts"][0]["number"], receipt["number"]);
    let raw = format!("receipts/{}", text(&receipt["id"]));
    f.get(&c.other, &raw, 403).await;
    assert_eq!(f.get(&c.lead, &raw, 200).await["data"], original);

    f.request("POST", "auth/logout", &c.chair, json!({}), 200)
        .await;
    f.get(&c.chair, &detail, 401).await;
    f.submit_plan(&c.lead).await;
    push::sweep(&f.pool, &phone).await.unwrap();
    assert!(!phone.received().contains(&chair));
    c.f.finish().await
}
