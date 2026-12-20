use super::*;
#[path = "regular.rs"]
mod regular;
struct Group {
    f: Fixture,
    tokens: Vec<String>,
    room: Uuid,
    url: String,
}
impl Group {
    async fn lobby(project: bool) -> Result<Self> {
        let f = Fixture::council().await?;
        let mut tokens = vec![];
        for i in 0..8 {
            tokens.push(f.sign_in(i).await);
        }
        let room = if project {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO rooms(org_id,term_id,kind,name)
                 SELECT org_id,id,'project','체육 준비단' FROM terms RETURNING id",
            )
            .fetch_one(&f.pool)
            .await?;
            sqlx::query(
                "INSERT INTO room_members(org_id,term_id,room_id,membership_id)
                 SELECT org_id,term_id,$1,id FROM memberships WHERE user_id<>$2",
            )
            .bind(id)
            .bind(f.user(7).parse::<Uuid>()?)
            .execute(&f.pool)
            .await?;
            id
        } else {
            f.room("전체 광장").await?
        };
        let path = format!("rooms/{room}/meetings");
        let invited = (0..7).map(|n| f.user(n)).collect::<Vec<_>>();
        let new = json!({"title":"체육대회 준비","agenda":["장소","장비"],"invited":invited});
        f.post(&path, &tokens[4], new.clone(), 403).await;
        let a = f
            .change("POST", &path, &tokens[0], new.clone(), "open", 200)
            .await;
        assert_eq!(
            a,
            f.change("POST", &path, &tokens[0], new.clone(), "open", 200)
                .await
        );
        f.post(&path, &tokens[0], new, 409).await;
        let url = format!("meetings/{}", text(&a["id"]));
        Ok(Self {
            f,
            tokens,
            room,
            url,
        })
    }
    async fn post(&self, i: usize, op: &str, body: Value, status: u16) {
        self.f
            .post(&format!("{}/{op}", self.url), &self.tokens[i], body, status)
            .await;
    }
    async fn load(&self, i: usize) -> Value {
        self.f.get(&self.tokens[i], &self.url, 200).await["meeting"].clone()
    }
    async fn live(project: bool) -> Result<Self> {
        let g = Self::lobby(project).await?;
        for i in 1..7 {
            g.post(i, "join", json!({"consent":true}), 200).await;
        }
        g.post(0, "start", json!({"revision":1}), 200).await;
        Ok(g)
    }
    async fn vote(&self, secret: bool, excluded: Vec<&str>) -> String {
        self.post(0,"votes",json!({"revision":2,"secret":secret,"title":"운동장 사용","options":["찬성","반대","기권"],"deadline":now()+3600,"excluded":excluded}),200).await;
        format!("votes/{}", text(&self.load(1).await["polls"][0]["id"]))
    }
    fn notes(&self, n: i32) -> Value {
        json!({"revision":n,"notes":[{"discussion":"운동장 검토","decision":"학생회관 앞"},{"discussion":"천막","decision":"대여"}],
            "tasks":[{"title":"장소 예약","owner":self.f.user(4),"backup":self.f.user(5),"weight":3,"due":"2027-01-09"}]})
    }
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn attendance_and_corrections_are_bound_to_the_active_agenda() -> Result {
    let g = Group::lobby(false).await?;
    let room = g.room;
    let f = &g.f;
    g.post(7, "join", json!({}), 403).await;
    for i in 1..6 {
        g.post(i, "join", json!({"consent":false}), 200).await;
    }
    g.post(0, "start", json!({"revision":1}), 409).await;
    g.post(6, "join", json!({"consent":true}), 200).await;
    g.post(0, "start", json!({"revision":1}), 409).await;
    for i in [2, 3] {
        g.post(i, "join", json!({"consent":true}), 200).await;
    }
    g.post(0, "start", json!({"revision":1}), 200).await;
    let path = format!("rooms/{room}/messages");
    f.post(&path, &g.tokens[7], json!({"body":"불가"}), 403)
        .await;
    let msg = f
        .post(&path, &g.tokens[1], json!({"body":"논의"}), 200)
        .await;
    let edit = format!("messages/{}", text(&msg["id"]));
    f.change(
        "DELETE",
        &edit,
        &g.tokens[1],
        json!({"version":1}),
        "delete",
        403,
    )
    .await;
    f.change(
        "PATCH",
        &edit,
        &g.tokens[1],
        json!({"version":1,"body":"정정"}),
        "correct",
        200,
    )
    .await;
    g.post(1, "agenda/next", json!({"revision":2}), 403).await;
    g.post(0, "agenda/next", json!({"revision":2}), 200).await;
    g.post(0, "agenda/next", json!({"revision":2}), 409).await;
    let page = f.get(&g.tokens[2], &path, 200).await;
    assert_eq!(page["messages"][0]["event"], "agenda");
    assert_eq!(page["messages"][0]["agenda_number"], 2);
    assert_eq!(page["messages"][1]["agenda_number"], 1);
    sqlx::query("UPDATE meeting_members SET seen_at=now()-interval '2 minutes' WHERE user_id=$1")
        .bind(f.user(1).parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    g.post(0,"votes",json!({"revision":3,"title":"정족수","options":["예","아니요"],"secret":false,"deadline":now()+100}),409).await;
    g.post(0, "end", json!({"revision":3}), 200).await;
    f.change(
        "PATCH",
        &edit,
        &g.tokens[1],
        json!({"version":2,"body":"사후 정정"}),
        "late",
        403,
    )
    .await;
    g.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn secret_vote_hides_choices_and_counts_each_member_once() -> Result {
    let g = Group::live(true).await?;
    let vote = g.vote(true, vec![g.f.user(6)]).await;
    let path = format!("{vote}/ballots");
    let f = &g.f;
    f.post(&path, &g.tokens[6], json!({"choice":0}), 403).await;
    f.post(&path, &g.tokens[7], json!({"choice":0}), 403).await;
    let (x, y) = tokio::join!(
        f.send_with_key(
            "POST",
            &path,
            &g.tokens[1],
            json!({"choice":0}),
            Some("private-a")
        ),
        f.send_with_key(
            "POST",
            &path,
            &g.tokens[1],
            json!({"choice":0}),
            Some("private-b")
        )
    );
    assert!(matches!((x.0, y.0), (200, 409) | (409, 200)));
    let state = g.load(1).await;
    let poll = &state["polls"][0];
    assert_eq!(poll["voted"], true);
    assert!(poll["counts"].is_null() && poll["named"].is_null() && poll["result"].is_null());
    g.post(0, "end", json!({"revision":2}), 409).await;
    f.post(&format!("{vote}/close"), &g.tokens[0], json!({}), 409)
        .await;
    for i in [0, 2, 3, 4, 5] {
        f.post(
            &path,
            &g.tokens[i],
            json!({"choice":if i>=4{1}else{0}}),
            200,
        )
        .await;
    }
    f.post(&format!("{vote}/close"), &g.tokens[0], json!({}), 200)
        .await;
    let closed = g.load(0).await;
    assert_eq!(closed["polls"][0]["counts"], json!([4, 2, 0]));
    assert_eq!(closed["polls"][0]["named"], json!([]));
    let counts:(i64,i64,i64)=sqlx::query_as("SELECT count(*),count(selection),(SELECT count(*) FROM approval_requests WHERE request_key LIKE 'private-%') FROM vote_participation")
        .fetch_one(&f.pool).await?;
    assert_eq!(counts, (6, 0, 0));
    g.post(0, "end", json!({"revision":2}), 200).await;
    g.post(0, "minutes", g.notes(3), 200).await;
    g.post(1, "confirm", json!({"revision":4}), 200).await;
    sqlx::query("UPDATE meetings SET posted_at=clock_timestamp()-interval '73 hours'")
        .execute(&f.pool)
        .await?;
    server::sweep_minutes(&f.pool)
        .await
        .map_err(|_| "sweep failed")?;
    server::sweep_minutes(&f.pool)
        .await
        .map_err(|_| "sweep failed")?;
    let state = g.load(0).await;
    assert_eq!(state["phase"], "done");
    assert_eq!(
        state["members"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| u["deemed"] == true)
            .count(),
        6
    );
    let doc = f
        .get(
            &g.tokens[7],
            &format!("records/{}", text(&state["record_id"])),
            200,
        )
        .await;
    assert!(text(&doc["body"]).contains("찬성 4표"));
    assert_eq!(doc["actions"], json!(["read"]));
    assert!(doc.get("room_id").is_none());
    f.get(&g.tokens[7], &g.url, 403).await;
    f.get(&g.tokens[7], &format!("rooms/{}/messages", g.room), 403)
        .await;
    assert!(!text(&doc["body"]).contains(&format!("{} · 찬성", text(&f.account(1)["name"]))));
    g.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn named_tie_deadline_and_confirmations_publish_tasks_atomically() -> Result {
    let g = Group::live(false).await?;
    let vote = g.vote(false, vec![]).await;
    let f = &g.f;
    for i in 0..2 {
        f.post(
            &format!("{vote}/ballots"),
            &g.tokens[i],
            json!({"choice":i}),
            200,
        )
        .await;
    }
    sqlx::query("UPDATE votes SET closes_at=clock_timestamp()-interval '1 second'")
        .execute(&f.pool)
        .await?;
    f.post(
        &format!("{vote}/ballots"),
        &g.tokens[2],
        json!({"choice":1}),
        409,
    )
    .await;
    g.post(0, "end", json!({"revision":2}), 409).await;
    f.post(
        &format!("{vote}/decide"),
        &g.tokens[1],
        json!({"choice":0}),
        403,
    )
    .await;
    f.post(
        &format!("{vote}/decide"),
        &g.tokens[0],
        json!({"choice":0}),
        200,
    )
    .await;
    g.post(0, "end", json!({"revision":2}), 200).await;
    let mut bad = g.notes(3);
    bad["tasks"][0]["due"] = json!("2026-02-30");
    g.post(0, "minutes", bad, 400).await;
    for (field, bad) in [
        ("weight", json!(4)),
        ("backup", json!(f.user(4))),
        ("backup", json!(f.user(7))),
        ("backup", Value::Null),
    ] {
        let mut v = g.notes(3);
        v["tasks"][0][field] = bad;
        g.post(0, "minutes", v, 400).await;
    }
    g.post(0, "minutes", g.notes(3), 200).await;
    assert!(g.load(7).await["minutes"].is_null());
    g.post(7, "confirm", json!({"revision":4}), 403).await;
    g.post(1, "confirm", json!({"revision":4}), 200).await;
    g.post(0, "minutes", g.notes(4), 200).await;
    assert_eq!(g.load(1).await["confirmed"], false);
    g.post(1, "confirm", json!({"revision":4}), 409).await;
    for i in 0..5 {
        g.post(i, "confirm", json!({"revision":5}), 200).await;
    }
    assert!(g.load(0).await["record_id"].is_null());
    tokio::join!(
        g.post(5, "confirm", json!({"revision":5}), 200),
        g.post(6, "confirm", json!({"revision":5}), 200)
    );
    let state = g.load(0).await;
    assert_eq!(state["registered_tasks"][0]["title"], "장소 예약");
    let work = f.get(&g.tokens[5], &f.collection("tasks"), 200).await;
    assert_eq!(work["tasks"][0]["weight"], 3);
    assert_eq!(work["tasks"][0]["mine"], false);
    assert_eq!(work["tasks"][0]["minutes"], true);
    assert_eq!(work["tasks"][0]["record_id"], state["record_id"]);
    let schedule = format!("{}&month=2027-01", f.collection("events"));
    let tasks = f.get(&g.tokens[4], &schedule, 200).await;
    assert!(
        tasks["deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["title"] == "장소 예약" && row["record_id"] == state["record_id"])
    );
    let guest = f.get(&g.tokens[7], &schedule, 200).await;
    assert!(
        guest["deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["title"] != "장소 예약")
    );
    let doc = f
        .get(
            &g.tokens[7],
            &format!("records/{}", text(&state["record_id"])),
            200,
        )
        .await;
    assert_eq!(doc["kind"], "minutes");
    for part in [
        "학회장 결정 · 찬성",
        "장소 예약",
        "2027-01-09",
        "시험 학회장 · 찬성",
    ] {
        assert!(text(&doc["body"]).contains(part), "{part}");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM meeting_tasks")
        .fetch_one(&f.pool)
        .await?;
    assert_eq!(count, 1);
    g.f.finish().await
}
