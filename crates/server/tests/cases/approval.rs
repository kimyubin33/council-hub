//! Exercise the API, not an in-memory substitute. Each test owns its schema.
use super::{Fixture, Result, now, text};
use serde_json::{Value, json};
use server::{TotpKey, seed_dev};
use totp_rs::TOTP;
use uuid::Uuid;

const CHAIR: usize = 0;
const VICE: usize = 1;
const TREASURER: usize = 2;
const PLANNING: usize = 4;
const PR: usize = 6;

#[path = "budgets.rs"]
mod budgets;
#[path = "calendar.rs"]
mod calendar;
#[path = "chat.rs"]
mod chat;
#[path = "council.rs"]
mod council;
#[path = "expenses.rs"]
mod expenses;
#[path = "hub.rs"]
mod hub;
#[path = "meetings.rs"]
mod meetings;
#[path = "notifications.rs"]
mod notifications;
#[path = "rules.rs"]
mod rules;
#[path = "settings.rs"]
mod settings;

impl Fixture {
    async fn open_at_zero(&self, cash: &str, chair: &str, vice: &str) {
        let doc = self
            .post(
                &self.collection("openings"),
                cash,
                json!({"date":"2019-01-01","initial":"0","verified":"0","rows":[]}),
                200,
            )
            .await;
        let path = format!("documents/{}/approve", text(&doc["id"]));
        for actor in [chair, vice] {
            self.post(&path, actor, json!({"target":doc["target"]}), 200)
                .await;
        }
    }
    async fn council() -> Result<Self> {
        let mut f = Self::empty().await?;
        f.seed = seed_dev(&f.pool, &TotpKey::from_hex(&"9f".repeat(32))?)
            .await
            .unwrap();
        Ok(f)
    }
    fn account(&self, index: usize) -> &Value {
        &self.seed["accounts"][index]
    }
    fn user(&self, index: usize) -> &str {
        text(&self.account(index)["user_id"])
    }
    async fn sign_in(&self, index: usize) -> String {
        let a = self.account(index);
        let mut r = self.login(a, "결재 시험", text(&a["password"]), 200).await;
        if a["totp_required"] == true {
            let otp = TOTP::from_url(text(&a["otpauth_url"])).unwrap();
            r = self.confirm(&r, &otp.generate(now()), 200).await;
        }
        text(&r["token"]).to_owned()
    }
    async fn post(&self, path: &str, token: &str, body: Value, status: u16) -> Value {
        self.change(
            "POST",
            path,
            token,
            body,
            &Uuid::now_v7().to_string(),
            status,
        )
        .await
    }
    fn collection(&self, name: &str) -> String {
        format!("{name}?term_id={}", self.term())
    }
    async fn submit_plan(&self, token: &str) -> (String, Value) {
        let draft = json!({"title":"학과 행사 계획안","body":"12월 19일","department_id":self.department(1)});
        let doc = self
            .post(
                &self.collection("documents"),
                token,
                json!({"kind":"plan","draft":draft}),
                200,
            )
            .await;
        let path = format!("documents/{}", text(&doc["id"]));
        let sent = self
            .post(&format!("{path}/submit"), token, json!({"revision":1}), 200)
            .await;
        (path, sent["target"].clone())
    }
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn publication_privacy_revision_and_two_fresh_signatures() -> Result {
    let f = Fixture::council().await?;
    let author = f.sign_in(PLANNING).await;
    let outsider = f.sign_in(PR).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let collection = f.collection("documents");
    let draft =
        json!({"kind":"plan","draft":{"title":"보완할 행사 계획","department_id":f.department(1)}});
    f.request("POST", &collection, &author, draft.clone(), 400)
        .await;
    f.post(&collection, &outsider, draft.clone(), 403).await;
    let doc = f
        .change("POST", &collection, &author, draft.clone(), "draft", 200)
        .await;
    assert_eq!(
        doc,
        f.change("POST", &collection, &author, draft, "draft", 200)
            .await
    );
    f.change("POST", &collection, &author, json!({}), "draft", 409)
        .await;
    let path = format!("documents/{}", text(&doc["id"]));
    f.get(&outsider, &path, 404).await;
    f.get(&chair, &path, 404).await;
    let search = format!("{}&q=%EB%B3%B4%EC%99%84%ED%95%A0", f.collection("search"));
    assert_eq!(f.get(&outsider, &search, 200).await["records"], json!([]));
    let check = format!("{path}/precheck");
    assert_eq!(
        f.post(&check, &author, json!({}), 200).await["missing"],
        json!(["body"])
    );
    let submit = format!("{path}/submit");
    f.post(&submit, &author, json!({"revision":1}), 400).await;
    let edit = json!({"revision":1,"body":"기존 내용"});
    f.change("PATCH", &path, &author, edit.clone(), "edit", 200)
        .await;
    f.change("PATCH", &path, &author, edit, "overwrite", 409)
        .await;
    f.post(&submit, &author, json!({"revision":1}), 409).await;
    assert_eq!(f.post(&check, &author, json!({}), 200).await["ready"], true);
    let first = f.post(&submit, &author, json!({"revision":2}), 200).await;
    let t = &first["target"];
    let vote = json!({"target":t});
    let approval = format!("{path}/approve");
    let reject = format!("{path}/reject");
    let comments = format!("{path}/comments");
    let comment = json!({"target":t,"body":"검토자 전용 의견"});
    f.post(&comments, &outsider, comment.clone(), 403).await;
    f.change("POST", &comments, &chair, comment.clone(), "note", 200)
        .await;
    f.change("POST", &comments, &chair, comment, "note", 200)
        .await;
    assert_eq!(
        f.get(&vice, &path, 200).await["comments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let record = format!("records/{}", text(&t["version"]));
    let public = f.get(&outsider, &record, 200).await;
    assert_eq!(public["body"], "기존 내용");
    assert!(public.get("names").is_none() && public.get("comments").is_none());
    let private = f.get(&vice, &path, 200).await;
    assert_eq!(private["author_name"], f.account(PLANNING)["name"]);
    assert_eq!(private["department"], "기획부");
    assert_eq!(private["positions"], json!(["President", "VicePresident"]));
    assert_eq!(
        private["comments"][0]["author_name"],
        f.account(CHAIR)["name"]
    );
    assert!(public.get("room_id").is_none() && !public.to_string().contains("의견"));
    assert_eq!(
        f.get(&outsider, &search, 200).await["records"][0]["id"],
        t["version"]
    );
    f.get(&outsider, &path, 404).await;
    f.post(&approval, &outsider, vote.clone(), 403).await;
    f.change(
        "PATCH",
        &path,
        &author,
        json!({"revision":3,"body":"변경"}),
        "late",
        409,
    )
    .await;
    let first_approval = f
        .change("POST", &approval, &chair, vote.clone(), "once", 200)
        .await;
    assert_eq!(first_approval["status"], "InReview");
    assert_eq!(
        f.change("POST", &approval, &chair, vote.clone(), "once", 200)
            .await,
        first_approval
    );
    f.post(&approval, &chair, vote.clone(), 409).await;
    f.post(&reject, &vice, json!({"target":t,"reason":"짧음"}), 400)
        .await;
    let rejected = f
        .post(
            &reject,
            &vice,
            json!({"target":t,"reason":"장소와 일정을 구체적으로 작성해 주세요"}),
            200,
        )
        .await;
    assert_eq!(rejected["status"], "Rejected");
    let revised = f
        .post(&format!("{path}/revise"), &author, t.clone(), 200)
        .await;
    let edited = f
        .change(
            "PATCH",
            &path,
            &author,
            json!({"revision":revised["revision"],"body":"강당에서 개최"}),
            "v2",
            200,
        )
        .await;
    assert_eq!(f.get(&outsider, &record, 200).await["status"], "Rejected");
    let second = f
        .post(
            &submit,
            &author,
            json!({"revision":edited["revision"]}),
            200,
        )
        .await;
    assert_eq!(second["decisions"], json!(["Pending", "Pending"]));
    f.post(&approval, &chair, vote, 409).await;
    let vote = json!({"target":second["target"]});
    let (a, b) = tokio::join!(
        f.post(&approval, &chair, vote.clone(), 200),
        f.post(&approval, &vice, vote, 200)
    );
    assert!(matches!(
        (text(&a["status"]), text(&b["status"])),
        ("Approved", "InReview") | ("InReview", "Approved")
    ));
    let final_doc = f.get(&author, &path, 200).await;
    assert_eq!(final_doc["status"], "Approved");
    assert_eq!(final_doc["versions"][0]["content"]["body"], "기존 내용");
    assert_eq!(final_doc["versions"][1]["content"]["body"], "강당에서 개최");
    assert_eq!(f.get(&outsider, &record, 200).await["body"], "기존 내용");
    assert_eq!(
        f.get(
            &outsider,
            &format!("records/{}", text(&second["target"]["version"])),
            200
        )
        .await["status"],
        "Approved"
    );
    for sql in [
        "UPDATE document_versions SET body='x'",
        "DELETE FROM comments",
        "UPDATE approval_steps SET reason=NULL",
    ] {
        assert!(sqlx::query(sql).execute(&f.pool).await.is_err());
    }
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn department_race_correction_and_conflict_recheck() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let lead = f.sign_in(PLANNING).await;
    let pr = f.sign_in(PR).await;
    let pr2 = f.sign_in(PR + 1).await;
    let (path, t) = f.submit_plan(&chair).await;
    let approve = format!("{path}/approve");
    let vote = json!({"target":t});
    f.post(&approve, &chair, vote.clone(), 403).await;
    f.post(&approve, &pr, vote.clone(), 403).await;
    f.post(&approve, &lead, vote.clone(), 200).await;
    let corrected = f
        .change(
            "PATCH",
            &format!("{path}/department"),
            &vice,
            json!({"target":t,"department_id":f.department(2)}),
            "correct",
            200,
        )
        .await;
    assert_eq!(corrected["target"]["round"], 2);
    assert_eq!(corrected["decisions"], json!(["Pending", "Pending"]));
    assert_eq!(f.inbox(&lead).await["unread"], 0);
    assert_eq!(f.inbox(&pr).await["notifications"][0]["round"], 2);
    assert_eq!(f.inbox(&pr2).await["unread"], 1);
    assert_eq!(f.inbox(&vice).await["unread"], 1);
    f.post(&approve, &vice, vote, 409).await;
    let vote = json!({"target":corrected["target"]});
    f.post(&approve, &lead, vote.clone(), 403).await;
    let (first, second) = tokio::join!(
        f.send_with_key("POST", &approve, &pr, vote.clone(), Some("first")),
        f.send_with_key("POST", &approve, &pr2, vote.clone(), Some("second"))
    );
    assert!(matches!((first.0, second.0), (200, 409) | (409, 200)));
    assert_eq!(f.inbox(&pr).await["unread"], 0);
    assert_eq!(f.inbox(&pr2).await["unread"], 0);
    sqlx::query(
        "INSERT INTO document_conflicts(org_id,term_id,document_id,user_id,created_by)
        SELECT org_id,term_id,id,$1,created_by FROM documents",
    )
    .bind(f.user(VICE).parse::<Uuid>()?)
    .execute(&f.pool)
    .await?;
    f.post(&approve, &vice, vote.clone(), 403).await;
    assert_eq!(f.inbox(&vice).await["unread"], 0);
    sqlx::query("DELETE FROM document_conflicts")
        .execute(&f.pool)
        .await?;
    assert_eq!(
        f.post(&approve, &vice, vote, 200).await["status"],
        "Approved"
    );
    let detail = f.get(&chair, &path, 200).await;
    assert_eq!(
        detail["versions"][0]["previous_reviews"][0]["steps"][1]["decision"],
        "Approved"
    );
    let record = f
        .get(&lead, &format!("records/{}", text(&t["version"])), 200)
        .await;
    assert_eq!(record["department_id"], f.department(2));
    assert!(record.get("room_id").is_none());
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn delegated_signature_survives_verified_return_but_authority_ends() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let lead = f.sign_in(PLANNING).await;
    let treasurer = f.sign_in(TREASURER).await;
    let list = f.collection("delegations");
    let appoint = json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+3600});
    f.post(&list, &lead, appoint.clone(), 403).await;
    let entry = f.post(&list, &chair, appoint.clone(), 200).await;
    assert_eq!(entry["status"], "Active");
    f.post(&list, &vice, appoint, 409).await;
    let end = format!("delegations/{}/end", text(&entry["id"]));
    f.post(&end, &treasurer, json!({}), 403).await;
    let (path, t) = f.submit_plan(&lead).await;
    let approval = format!("{path}/approve");
    let vote = json!({"target":t});
    f.post(&approval, &chair, vote.clone(), 403).await;
    f.post(&approval, &treasurer, vote.clone(), 403).await;
    let on_behalf = json!({"target":t,"delegation_id":entry["id"]});
    let inbox = f.get(&treasurer, &f.collection("documents"), 200).await;
    assert_eq!(inbox["documents"][0]["delegation_id"], entry["id"]);
    f.post(&approval, &treasurer, on_behalf, 200).await;
    let (other, t2) = f.submit_plan(&lead).await;
    let a = f.account(CHAIR);
    let challenge = f.login(a, "복귀", text(&a["password"]), 200).await;
    assert_eq!(challenge["totp_required"], true);
    f.confirm(&challenge, "bad", 401).await;
    assert_eq!(
        f.get(&lead, &list, 200).await["delegations"][0]["status"],
        "Active"
    );
    let otp = TOTP::from_url(text(&a["otpauth_url"])).unwrap();
    f.confirm(&challenge, &otp.generate(now() + 30), 200).await;
    assert_eq!(
        f.get(&lead, &list, 200).await["delegations"][0]["status"],
        json!({"Ended":"Returned"})
    );
    f.post(
        &format!("{other}/approve"),
        &treasurer,
        json!({"target":t2,"delegation_id":entry["id"]}),
        409,
    )
    .await;
    f.post(
        &format!("{other}/approve"),
        &chair,
        json!({"target":t2}),
        200,
    )
    .await;
    assert_eq!(
        f.post(&approval, &vice, vote, 200).await["status"],
        "Approved"
    );
    let detail = f.get(&lead, &path, 200).await;
    let signature = &detail["versions"][0]["review"]["steps"][0];
    assert_eq!(signature["delegation"]["absent"], f.user(CHAIR));
    assert_eq!(signature["reviewer"], f.user(TREASURER));
    assert_eq!(
        detail["names"][f.user(TREASURER)],
        f.account(TREASURER)["name"]
    );
    assert!(detail["names"].get(f.user(PR)).is_none());
    assert!(signature["decided_at"].is_number());
    let events: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log
        WHERE action IN ('DELEGATION_STARTED','DELEGATION_ENDED') ORDER BY seq",
    )
    .fetch_all(&f.pool)
    .await?;
    assert_eq!(events, ["DELEGATION_STARTED", "DELEGATION_ENDED"]);
    let future = f
        .post(
            &list,
            &chair,
            json!({"mode":"schedule","delegate":f.user(TREASURER),
        "starts_at":now()+3600,"ends_at":now()+7200}),
            200,
        )
        .await;
    assert_eq!(future["status"], "Scheduled");
    let cancel = format!("delegations/{}/end", text(&future["id"]));
    f.post(&cancel, &vice, json!({}), 403).await;
    f.post(&cancel, &chair, json!({}), 200).await;
    f.post(&cancel, &chair, json!({}), 409).await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn consent_requires_week_majority_and_other_officer_across_requests() -> Result {
    let f = Fixture::council().await?;
    let vice = f.sign_in(VICE).await;
    let treasurer = f.sign_in(TREASURER).await;
    let mut leads = vec![];
    for index in PLANNING..PLANNING + 5 {
        leads.push(f.sign_in(index).await);
    }
    let list = f.collection("delegations");
    let proposal = |path: &str, t: &Value| {
        json!({"mode":"propose","delegate":f.user(TREASURER),
        "absent":f.user(CHAIR),"document_id":path.strip_prefix("documents/").unwrap(),
        "target":t,"ends_at":now()+5000})
    };
    let (fresh, t) = f.submit_plan(&leads[0]).await;
    f.post(&list, &vice, proposal(&fresh, &t), 409).await;
    assert_eq!(
        f.get(&vice, &list, 200).await["eligible_requests"],
        json!([])
    );
    // Backdate only newly inserted requests in this disposable schema.
    // The command API has no parameter for a client clock or a vote count.
    sqlx::raw_sql("CREATE FUNCTION week_old() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN NEW.requested_at:=NEW.requested_at-604800; RETURN NEW; END; $$;
        CREATE TRIGGER test_wait BEFORE INSERT ON approval_rounds FOR EACH ROW EXECUTE FUNCTION week_old();")
        .execute(&f.pool).await?;
    let (path, t) = f.submit_plan(&leads[0]).await;
    let choices = f.get(&vice, &list, 200).await;
    assert_eq!(choices["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(choices["eligible_requests"][0]["target"], t);
    assert_eq!(choices["eligible_requests"][0]["absent"], f.user(CHAIR));
    let proposed = f.post(&list, &vice, proposal(&path, &t), 200).await;
    assert_eq!(proposed["required_leads"], 5);
    assert_eq!(proposed["consent_count"], 0);
    let consent = format!("delegations/{}/consent", text(&proposed["id"]));
    f.post(&consent, &treasurer, json!({}), 403).await;
    let vote = json!({"target":t,"delegation_id":proposed["id"]});
    let approval = format!("{path}/approve");
    for lead in &leads {
        let status = f.post(&consent, lead, json!({}), 200).await;
        assert_eq!(status["status"], "Collecting");
    }
    f.post(&consent, &leads[0], json!({}), 409).await;
    f.post(&approval, &treasurer, vote.clone(), 409).await;
    assert_eq!(
        f.post(&consent, &vice, json!({}), 200).await["status"],
        "Active"
    );
    f.post(&approval, &treasurer, vote, 200).await;
    assert_eq!(
        f.post(&approval, &vice, json!({"target":t}), 200).await["status"],
        "Approved"
    );
    let visible = f.get(&leads[0], &list, 200).await;
    assert!(visible["delegations"][0].get("consents").is_none());
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE user_id=$1")
        .bind(f.user(TREASURER).parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    assert_eq!(
        f.get(&vice, &list, 200).await["delegations"][0]["status"],
        json!({"Ended":"MembershipChanged"})
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn role_grants_freeze_and_archive_is_read_only() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let lead = f.sign_in(PLANNING).await;
    let admin = f.sign_in(PR).await;
    sqlx::query("UPDATE memberships SET role='ADMIN',department_id=NULL WHERE user_id=$1")
        .bind(f.user(PR).parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    let (path, target) = f.submit_plan(&lead).await;
    let vote = json!({"target":target});
    let approve = format!("{path}/approve");
    f.get(&admin, &path, 403).await;
    f.post(&approve, &admin, vote.clone(), 403).await;
    f.get(&chair, &format!("{path}?term_id={}", Uuid::now_v7()), 404)
        .await;
    f.post(
        &approve,
        &chair,
        json!({"target":target,"role":"PRESIDENT"}),
        400,
    )
    .await;
    let invite = |address: &str| json!({"email":address,"role":"AUDITOR","term_id":f.term()});
    let ready = f
        .request("POST", "invites", &admin, invite("ready@example.test"), 200)
        .await;
    let pending = f
        .request(
            "POST",
            "invites",
            &admin,
            invite("pending@example.test"),
            200,
        )
        .await;
    for actor in [&chair, &vice] {
        f.request(
            "POST",
            &super::invite_path(&ready, "approve"),
            actor,
            Value::Null,
            200,
        )
        .await;
    }
    let appointment = f
        .post(
            &f.collection("delegations"),
            &chair,
            json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+600}),
            200,
        )
        .await;
    f.request(
        "POST",
        &super::invite_path(&pending, "approve"),
        &vice,
        Value::Null,
        403,
    )
    .await;
    f.accept(&ready, None, 403).await;
    f.post(
        &format!("delegations/{}/end", text(&appointment["id"])),
        &chair,
        json!({}),
        200,
    )
    .await;
    f.accept(&ready, None, 200).await;
    let auditor = text(&f.login(&ready, "감사", super::PASSWORD, 200).await["token"]).to_owned();
    f.get(&auditor, &f.collection("notifications"), 403).await;
    f.get(&admin, &f.collection("notifications"), 403).await;
    f.get(&auditor, &path, 200).await;
    f.post(&approve, &auditor, vote.clone(), 403).await;
    f.post(
        &format!("{path}/comments"),
        &auditor,
        json!({"target":target,"body":"금지"}),
        403,
    )
    .await;
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp()")
        .execute(&f.pool)
        .await?;
    f.post(&approve, &chair, vote, 403).await;
    f.get(&lead, &f.collection("notifications"), 403).await;
    f.get(&lead, &format!("records/{}", text(&target["version"])), 200)
        .await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn failed_receipt_rolls_back_publication_and_identical_retries_share_one_commit() -> Result {
    let f = Fixture::start().await?;
    let author = f.signup(1).await;
    let payload = json!({"kind":"letter","draft":{"title":"연합 행사 공문","body":"참석 요청",
        "department_id":f.department(2)}});
    let draft = f
        .post(&f.collection("documents"), &author, payload, 200)
        .await;
    let path = format!("documents/{}", text(&draft["id"]));
    let submit = format!("{path}/submit");
    let body = json!({"revision":1});
    // Force failure after the version, steps and audit entry were inserted.
    sqlx::query(
        "ALTER TABLE approval_requests ADD CONSTRAINT test_failure CHECK(request_key<>'retry')",
    )
    .execute(&f.pool)
    .await?;
    f.change("POST", &submit, &author, body.clone(), "retry", 400)
        .await;
    assert_eq!(f.get(&author, &path, 200).await["status"], "Draft");
    let counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM document_versions),
        (SELECT count(*) FROM approval_steps),(SELECT count(*) FROM official_records),
        (SELECT count(*) FROM audit_log WHERE action='DOCUMENT_SUBMITTED')",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(counts, (0, 0, 0, 0));
    sqlx::query("ALTER TABLE approval_requests DROP CONSTRAINT test_failure")
        .execute(&f.pool)
        .await?;
    let (first, replay) = tokio::join!(
        f.change("POST", &submit, &author, body.clone(), "retry", 200),
        f.change("POST", &submit, &author, body, "retry", 200)
    );
    assert_eq!(first, replay);
    let commits: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action='DOCUMENT_SUBMITTED'")
            .fetch_one(&f.pool)
            .await?;
    assert_eq!(commits, 1);
    assert_eq!(
        f.get(&author, &path, 200).await["versions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    f.finish().await
}
