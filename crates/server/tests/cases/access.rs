//! The HTTP routes exercise the same sessions, migrations and audit checks as signup.
use super::{Fixture, PASSWORD, Result, invite_path, now, text};
use serde_json::{Value, json};
use uuid::Uuid;

impl Fixture {
    pub(super) fn term(&self) -> &str {
        text(&self.seed["term_id"])
    }
    pub(super) fn department(&self, index: usize) -> &str {
        text(&self.seed["departments"][index]["department_id"])
    }
    pub(super) async fn get(&self, token: &str, path: &str, status: u16) -> Value {
        self.request("GET", path, token, Value::Null, status).await
    }
    pub(super) async fn change(
        &self,
        verb: &str,
        path: &str,
        token: &str,
        body: Value,
        key: &str,
        status: u16,
    ) -> Value {
        let (actual, reply) = self.send_with_key(verb, path, token, body, Some(key)).await;
        assert_eq!(actual, status, "{verb} {path} {:?}", reply["error"]);
        reply
    }
    pub(super) async fn room(&self, name: &str) -> Result<Uuid> {
        Ok(
            sqlx::query_scalar("SELECT id FROM rooms WHERE name=$1 AND term_id=$2")
                .bind(name)
                .bind(self.term().parse::<Uuid>()?)
                .fetch_one(&self.pool)
                .await?,
        )
    }
    // Exercise a role change on an existing session without logging in again.
    async fn planning_lead(&self) -> Result<String> {
        let token = self.signup(0).await;
        sqlx::query("UPDATE memberships SET role='DEPT_LEAD',department_id=$1 WHERE role='ADMIN'")
            .bind(self.department(1).parse::<Uuid>()?)
            .execute(&self.pool)
            .await?;
        Ok(token)
    }
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn published_records_are_independent_from_chat_files_and_authorship() -> Result {
    let f = Fixture::start().await?;
    let lead = f.planning_lead().await?;
    let chair = f.signup(1).await;
    let term = f.term();
    let pr = f.room("홍보부").await?;
    let own = f.room("기획부").await?;
    let records = format!("records?term_id={term}");
    f.get("", &records, 401).await;
    f.get(&lead, "records", 400).await;
    f.get(&lead, &format!("{records}&role=PRESIDENT"), 400)
        .await;
    f.get(&lead, &format!("{records}&kind=secret"), 400).await;
    let me = f.get(&lead, &format!("me?term_id={term}"), 200).await;
    assert_eq!(me["member"]["role"], "DEPT_LEAD");
    assert_eq!(me["member"]["department_id"], f.department(1));
    let rooms = f.get(&lead, &format!("rooms?term_id={term}"), 200).await;
    assert_eq!(rooms["rooms"].as_array().unwrap().len(), 2);
    assert!(!rooms.to_string().contains("홍보부"));

    sqlx::query("INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,published_at)
        SELECT r.org_id,r.term_id,r.id,k,s,'축제 '||k,'공식 본문',now()+delay FROM rooms r CROSS JOIN
        (VALUES ('document','InReview',interval '0'),('minutes','Confirmed',interval '0'),
          ('ledger','Posted',interval '0'),('report','Scheduled',interval '0'),
          ('minutes','Draft',interval '0'),('document','Draft',interval '0'),
          ('ledger','Draft',interval '0'),('report','Reported',interval '1 day')) a(k,s,delay)
        WHERE r.id=$1").bind(pr).execute(&f.pool).await?;
    let hidden: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM record_versions WHERE status='Draft' OR published_at>now()",
    )
    .fetch_all(&f.pool)
    .await?;
    assert_eq!(hidden.len(), 4);
    for id in hidden {
        f.get(&lead, &format!("records/{id}"), 404).await;
    }
    let page = f.get(&lead, &records, 200).await;
    assert_eq!(page["records"].as_array().unwrap().len(), 4);
    for row in page["records"].as_array().unwrap() {
        assert!(row.get("room_id").is_none() && row.get("body").is_none());
        let path = format!("records/{}", text(&row["id"]));
        let detail = f.get(&lead, &path, 200).await;
        assert_eq!(detail["body"], "공식 본문");
        assert_eq!(detail["actions"], json!(["read"]));
        assert_eq!(detail["department"], "홍보부");
        assert!(detail.get("room_id").is_none());
        let full = f.get(&chair, &path, 200).await;
        assert_eq!(full["actions"], json!(["read", "open_room"]));
        f.request("PATCH", &path, &lead, json!({"body":"change"}), 405)
            .await;
    }
    let doc = f
        .get(
            &lead,
            &format!("{records}&kind=document&department_id={}", f.department(2)),
            200,
        )
        .await;
    assert_eq!(doc["records"].as_array().unwrap().len(), 1);
    let private_file:Uuid=sqlx::query_scalar("INSERT INTO files(org_id,term_id,room_id,name,created_by)
        SELECT r.org_id,r.term_id,r.id,'축제 비공개.pdf',m.user_id FROM rooms r
        JOIN memberships m ON m.term_id=r.term_id AND m.role='PRESIDENT' WHERE r.id=$1 RETURNING id")
        .bind(pr).fetch_one(&f.pool).await?;
    let chat = format!("rooms/{pr}/messages");
    let post = f
        .change(
            "POST",
            &chat,
            &chair,
            json!({"body":"축제 비공개 대화"}),
            "private",
            200,
        )
        .await;
    let msg = format!("messages/{}", text(&post["id"]));
    for path in [
        &chat,
        &format!("rooms/{pr}/files"),
        &format!("files/{private_file}"),
    ] {
        f.get(&lead, path, 403).await;
        f.get(&chair, path, 200).await;
    }
    f.change("POST", &chat, &lead, json!({"body":"x"}), "no-access", 403)
        .await;
    f.change(
        "PATCH",
        &msg,
        &lead,
        json!({"version":1,"body":"x"}),
        "no-edit",
        403,
    )
    .await;
    let own_post = f
        .change(
            "POST",
            &format!("rooms/{own}/messages"),
            &lead,
            json!({"body":"축제 기획"}),
            "own",
            200,
        )
        .await;
    let search = format!("search?term_id={term}&q=%EC%B6%95%EC%A0%9C");
    let matches = f.get(&lead, &search, 200).await;
    assert_eq!(matches["records"], page["records"]);
    assert_eq!(matches["messages"].as_array().unwrap().len(), 1);
    assert_eq!(matches["messages"][0]["id"], own_post["id"]);
    assert_eq!(matches["files"], json!([]));
    assert!(!matches.to_string().contains("비공개"));
    let all = f.get(&chair, &search, 200).await;
    assert_eq!(all["messages"].as_array().unwrap().len(), 2);
    assert_eq!(all["files"].as_array().unwrap().len(), 1);
    let own_chat = format!("rooms/{own}/messages");
    f.request("POST", &own_chat, &lead, json!({"body":"키 없음"}), 400)
        .await;
    f.change(
        "POST",
        &own_chat,
        &lead,
        json!({"body":"한".repeat(4000)}),
        "full",
        200,
    )
    .await;
    f.change(
        "POST",
        &own_chat,
        &lead,
        json!({"body":"한".repeat(4001)}),
        "too-long",
        400,
    )
    .await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn ten_council_accounts_plus_auditor_and_administrator_get_distinct_scopes() -> Result {
    let f = Fixture::start().await?;
    let admin = f.signup(0).await;
    let chair = f.signup(1).await;
    let vice = f.signup(2).await;
    let rooms_path = format!("rooms?term_id={}", f.term());
    let me_path = format!("me?term_id={}", f.term());
    let records_path = format!("records?term_id={}", f.term());
    let audit = format!("audit-log?term_id={}", f.term());
    let finance = format!("rooms/{}/messages", f.room("회계실").await?);
    let admin_view = f.get(&admin, &rooms_path, 200).await;
    assert_eq!(admin_view["rooms"], json!([]));
    f.get(&admin, &records_path, 403).await;
    f.get(&admin, &audit, 403).await;
    let settings = f.get(&admin, &me_path, 200).await;
    assert_eq!(settings["menus"], json!(["settings", "accounts"]));
    let officer_menus = json!([
        "settings", "rooms", "records", "reviews", "calendar", "ai", "finance", "rules"
    ]);
    for token in [&chair, &vice] {
        let me = f.get(token, &me_path, 200).await;
        assert_eq!(me["menus"], officer_menus);
        assert_eq!(me["read_only"], false);
        f.get(token, &audit, 403).await;
        let view = f.get(token, &rooms_path, 200).await;
        assert_eq!(view["rooms"].as_array().unwrap().len(), 7);
        f.get(token, &finance, 200).await;
        f.change("POST", &finance, token, json!({"body":"x"}), "denied", 403)
            .await;
    }
    for n in 0..9 {
        let role = match n {
            0 | 1 => "TREASURER",
            8 => "AUDITOR",
            _ => "DEPT_LEAD",
        };
        let dept = (n < 8).then(|| f.department(n / 2));
        let proposal = json!({"term_id":f.term(),"email":format!("member{n}@example.test"),
            "role":role,"department_id":dept});
        let invite = f.request("POST", "invites", &admin, proposal, 200).await;
        let approve = invite_path(&invite, "approve");
        for reviewer in [&chair, &vice] {
            f.request("POST", &approve, reviewer, Value::Null, 200)
                .await;
        }
        let login = if role == "TREASURER" {
            let otp = f.enroll(&invite).await;
            f.accept(&invite, Some(&otp.generate(now())), 200).await;
            let challenge = f.login(&invite, "PC", PASSWORD, 200).await;
            f.confirm(&challenge, &otp.generate(now() + 30), 200).await
        } else {
            f.accept(&invite, None, 200).await;
            f.login(&invite, "PC", PASSWORD, 200).await
        };
        let token = text(&login["token"]);
        let me = f.get(token, &me_path, 200).await;
        assert_eq!(me["member"]["role"], role);
        assert_eq!(me["member"]["department_id"], json!(dept));
        assert_eq!(me["read_only"], role == "AUDITOR");
        if role != "AUDITOR" {
            f.get(token, &audit, 403).await;
        }
        f.get(token, &records_path, 200).await;
        let view = f.get(token, &rooms_path, 200).await;
        let rooms = view["rooms"].as_array().unwrap();
        match role {
            "AUDITOR" => {
                assert_eq!(
                    me["menus"],
                    json!(["settings", "rooms", "records", "audit", "finance", "rules"])
                );
                let history = f.get(token, &audit, 200).await;
                let changes = f
                    .get(
                        token,
                        &format!(
                            "audit-log/changes?term_id={}&q=message&from=2020-01-01",
                            f.term()
                        ),
                        200,
                    )
                    .await;
                assert_eq!(changes["entries"].as_array().unwrap().len(), 2);
                assert!(!changes.to_string().contains("회계 메모"));
                let entries = history["entries"].as_array().unwrap();
                assert_eq!(entries.len(), 2);
                assert!(entries.iter().all(|e| e["target_type"] == "message"
                    && e.get("before_state").is_none()
                    && e.get("after_state").is_none()));
                assert!(!history.to_string().contains("회계 메모"));
                let older = f
                    .get(
                        token,
                        &format!("{audit}&before_seq={}", entries[0]["seq"]),
                        200,
                    )
                    .await;
                assert_eq!(older["entries"], json!([entries[1]]));
                assert_eq!(rooms.len(), 7);
                assert!(rooms.iter().all(|r| r["access"] == "read"));
                f.get(token, &finance, 200).await;
                f.change("POST", &finance, token, json!({"body":"x"}), "audit", 403)
                    .await;
            }
            "TREASURER" => {
                assert_eq!(me["menus"], officer_menus);
                assert_eq!(rooms.len(), 4);
                f.change(
                    "POST",
                    &finance,
                    token,
                    json!({"body":"회계 메모"}),
                    "finance",
                    200,
                )
                .await;
            }
            _ => {
                assert_eq!(
                    me["menus"],
                    json!([
                        "settings", "rooms", "records", "reviews", "calendar", "ai", "finance",
                        "rules"
                    ])
                );
                assert_eq!(rooms.len(), 2);
                assert!(
                    rooms
                        .iter()
                        .any(|r| r["kind"] == "department" && r["department_id"] == json!(dept))
                );
                f.get(token, &finance, 403).await;
            }
        }
    }
    let count: i64 = sqlx::query_scalar("SELECT count(DISTINCT user_id) FROM sessions")
        .fetch_one(&f.pool)
        .await?;
    assert_eq!(count, 12);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn different_roles_in_two_terms_do_not_combine() -> Result {
    let f = Fixture::start().await?;
    let token = f.planning_lead().await?;
    let old: Uuid = sqlx::query_scalar(
        "INSERT INTO terms(org_id,name,starts_on,ends_on)
         SELECT id,'지난 임기',CURRENT_DATE-400,CURRENT_DATE-10 FROM orgs RETURNING id",
    )
    .fetch_one(&f.pool)
    .await?;
    sqlx::query(
        "INSERT INTO memberships(org_id,term_id,user_id,role,created_at)
         SELECT org_id,$1,id,'AUDITOR',now()-interval '90 days' FROM users",
    )
    .bind(old)
    .execute(&f.pool)
    .await?;
    let terms = f.get(&token, "terms", 200).await;
    assert_eq!(terms["terms"].as_array().unwrap().len(), 2);
    let archive = f.get(&token, &format!("me?term_id={old}"), 200).await;
    assert_eq!(archive["member"]["role"], "AUDITOR");
    assert_eq!(archive["member"]["archived"], true);
    f.get(&token, &format!("audit-log?term_id={old}"), 200)
        .await;
    f.get(&token, &format!("audit-log?term_id={}", f.term()), 403)
        .await;
    let current = f
        .get(&token, &format!("me?term_id={}", f.term()), 200)
        .await;
    assert_eq!(current["member"]["role"], "DEPT_LEAD");
    assert_eq!(current["read_only"], false);
    let old_finance: Uuid =
        sqlx::query_scalar("SELECT id FROM rooms WHERE term_id=$1 AND kind='finance'")
            .bind(old)
            .fetch_one(&f.pool)
            .await?;
    let path = format!("rooms/{old_finance}/messages");
    f.get(&token, &path, 200).await;
    f.get(
        &token,
        &format!("rooms/{}/messages", f.room("회계실").await?),
        403,
    )
    .await;
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE term_id=$1")
        .bind(old)
        .execute(&f.pool)
        .await?;
    f.get(&token, &path, 404).await;
    f.get(&token, &format!("me?term_id={old}"), 403).await;
    f.get(&token, &format!("me?term_id={}", f.term()), 200)
        .await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn project_membership_edit_ownership_retries_and_archived_terms() -> Result {
    let f = Fixture::start().await?;
    let lead = f.planning_lead().await?;
    let chair = f.signup(1).await;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO rooms(org_id,term_id,kind,name)
        SELECT org_id,id,'project','기간제 프로젝트' FROM terms RETURNING id",
    )
    .fetch_one(&f.pool)
    .await?;
    let path = format!("rooms/{id}/messages");
    f.get(&lead, &path, 403).await;
    sqlx::query(
        "INSERT INTO room_members(org_id,term_id,room_id,membership_id,joined_at)
        SELECT org_id,term_id,$1,id,now()+interval '1 day' FROM memberships WHERE role='DEPT_LEAD'",
    )
    .bind(id)
    .execute(&f.pool)
    .await?;
    f.get(&lead, &path, 403).await;
    sqlx::query("UPDATE room_members SET joined_at=now()-interval '1 hour'")
        .execute(&f.pool)
        .await?;
    let body = json!({"body":"첫 메모"});
    let (one, two) = tokio::join!(
        f.change("POST", &path, &lead, body.clone(), "same", 200),
        f.change("POST", &path, &lead, body.clone(), "same", 200)
    );
    assert_eq!(one, two);
    let edit = format!("messages/{}", text(&one["id"]));
    f.change(
        "POST",
        &path,
        &lead,
        json!({"body":"바뀐 본문"}),
        "same",
        409,
    )
    .await;
    let updated = json!({"body":"수정 메모","version":1});
    f.change("PATCH", &edit, &chair, updated.clone(), "chair", 403)
        .await;
    let changed = f
        .change("PATCH", &edit, &lead, updated.clone(), "edit", 200)
        .await;
    assert_eq!(changed["version"], 2);
    f.change("PATCH", &edit, &lead, updated.clone(), "stale", 409)
        .await;
    let page = f.get(&lead, &path, 200).await;
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page["messages"][0]["body"], "수정 메모");
    let revisions: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM message_versions),
        (SELECT count(*) FROM audit_log WHERE target_type='message')",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(revisions, (2, 2));
    sqlx::query("UPDATE room_members SET left_at=clock_timestamp()")
        .execute(&f.pool)
        .await?;
    f.get(&lead, &path, 403).await;
    f.change("POST", &path, &lead, body, "same", 403).await;
    f.change("PATCH", &edit, &lead, updated, "edit", 403).await;

    let own = format!("rooms/{}/messages", f.room("기획부").await?);
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp()")
        .execute(&f.pool)
        .await?;
    f.get(&lead, &own, 200).await;
    f.change(
        "POST",
        &own,
        &lead,
        json!({"body":"닫힌 임기"}),
        "closed",
        403,
    )
    .await;
    f.change(
        "POST",
        &path,
        &chair,
        json!({"body":"닫힌 임기"}),
        "closed",
        403,
    )
    .await;
    let me = f.get(&lead, &format!("me?term_id={}", f.term()), 200).await;
    assert_eq!(me["read_only"], true);
    assert_eq!(
        me["menus"],
        json!(["settings", "rooms", "records", "finance", "rules"])
    );
    assert_eq!(me["member"]["archived"], true);
    let relogin = f
        .login(&f.seed["invites"][0], "다시 로그인", PASSWORD, 200)
        .await;
    f.get(text(&relogin["token"]), &own, 200).await;
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE role='DEPT_LEAD'")
        .execute(&f.pool)
        .await?;
    f.get(&lead, &own, 401).await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn records_and_cursors_do_not_cross_organizations_or_unassigned_terms() -> Result {
    let f = Fixture::start().await?;
    let token = f.planning_lead().await?;
    let term = f.term();
    let home = f.room("기획부").await?;
    sqlx::raw_sql(
        "INSERT INTO orgs(name) VALUES('다른 조직');
        INSERT INTO terms(org_id,name,starts_on,ends_on)
        SELECT id,'다른 임기',CURRENT_DATE-1,CURRENT_DATE+1 FROM orgs;
        INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,published_at)
        SELECT r.org_id,r.term_id,r.id,'report','Reported','범위 밖','외부 본문',now()
        FROM rooms r JOIN terms t ON r.term_id=t.id WHERE r.kind='plaza' AND t.name='다른 임기';",
    )
    .execute(&f.pool)
    .await?;
    let other: Vec<(Uuid, Uuid, Uuid)> =
        sqlx::query_as("SELECT term_id,id,room_id FROM official_records")
            .fetch_all(&f.pool)
            .await?;
    assert_eq!(other.len(), 2);
    sqlx::query(
        "INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,published_at)
        SELECT r.org_id,r.term_id,r.id,'document','Approved','기록 '||n,'축제',now()
        FROM rooms r CROSS JOIN generate_series(1,53) n WHERE r.id=$1",
    )
    .bind(home)
    .execute(&f.pool)
    .await?;
    let terms = f.get(&token, "terms", 200).await;
    assert_eq!(terms["terms"].as_array().unwrap().len(), 1);
    let url = format!("records?term_id={term}");
    let first = f.get(&token, &url, 200).await;
    assert_eq!(first["records"].as_array().unwrap().len(), 50);
    let second = f
        .get(
            &token,
            &format!("{url}&cursor={}", text(&first["next_cursor"])),
            200,
        )
        .await;
    assert!(second["next_cursor"].is_null());
    let ids: std::collections::HashSet<_> = [&first, &second]
        .into_iter()
        .flat_map(|p| p["records"].as_array().unwrap())
        .map(|r| text(&r["id"]))
        .collect();
    assert_eq!(ids.len(), 53);
    for (foreign, record, room) in other {
        f.get(&token, &format!("records?term_id={foreign}"), 403)
            .await;
        f.get(&token, &format!("rooms?term_id={foreign}"), 403)
            .await;
        f.get(&token, &format!("records/{record}"), 404).await;
        f.get(&token, &format!("rooms/{room}/messages"), 404).await;
        f.get(
            &token,
            &format!("rooms/{home}/messages?term_id={foreign}"),
            404,
        )
        .await;
        let invalid_page = f.get(&token, &format!("{url}&cursor={record}"), 200).await;
        assert_eq!(invalid_page["records"], json!([]));
    }
    let wrong_role = f
        .get(&token, &format!("{url}&org_id={}", Uuid::now_v7()), 400)
        .await;
    assert_eq!(wrong_role["error"]["code"], "INVALID_INPUT");
    f.finish().await
}
