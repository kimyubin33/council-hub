use super::*;
fn today() -> time::Date {
    (time::OffsetDateTime::now_utc() + time::Duration::hours(9)).date()
}
fn schedule(day: time::Date) -> Value {
    json!({"op":"schedule","first_day":day.to_string(),"every_weeks":2,"at_minute":1110,"revision":0})
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn cadence_and_personal_check_ins_keep_this_week_on_revisions() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(0).await;
    let lead = f.sign_in(4).await;
    let url = f.collection("weekly");
    let hub = f.collection("hub");
    let first = today() + time::Duration::days(7);
    let mut config = schedule(first);
    f.change("PUT", &url, &lead, config.clone(), "denied", 403)
        .await;
    config["every_weeks"] = json!(3);
    f.change("PUT", &url, &chair, config.clone(), "invalid", 400)
        .await;
    config["every_weeks"] = json!(2);
    for _ in 0..2 {
        let v = f
            .change("PUT", &url, &chair, config.clone(), "new", 200)
            .await;
        assert_eq!(v["revision"], 1);
    }
    f.change("PUT", &url, &chair, config.clone(), "old", 409)
        .await;
    let home = f.get(&lead, &hub, 200).await;
    let w = &home["weekly"]["weeks"][0];
    assert_eq!(home["weekly"]["upcoming"], first.to_string());
    assert_eq!(w["current"], true);
    assert!(w["regular_on"].is_null());
    assert_eq!(w["notes"].as_array().unwrap().len(), 10);
    let calendar = f
        .get(
            &lead,
            &format!(
                "{}&month={}",
                f.collection("events"),
                &first.to_string()[..7]
            ),
            200,
        )
        .await;
    assert!(
        calendar["deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["weekly"] == true && d["title"] == "정기 회의")
    );
    let mut entry = json!({"op":"check","revision":0,"monday":"2000-01-03","finished":"회의","planned":"공지","blocked":"없음"});
    f.change("PUT", &url, &lead, entry.clone(), "past", 409)
        .await;
    entry["monday"] = w["monday"].clone();
    f.change("PUT", &url, &lead, entry.clone(), "one", 200)
        .await;
    f.change("PUT", &url, &lead, entry.clone(), "stale", 409)
        .await;
    entry["revision"] = json!(1);
    entry["finished"] = json!("검토");
    f.change("PUT", &url, &lead, entry.clone(), "two", 200)
        .await;
    config["revision"] = json!(1);
    config["every_weeks"] = json!(4);
    f.change("PUT", &url, &chair, config, "change", 200).await;
    let h = f.get(&chair, &hub, 200).await;
    assert_eq!(h["weekly"]["config"]["every_weeks"], 4);
    let week = &h["weekly"]["weeks"][0];
    assert_eq!(week["every_weeks"], 2);
    assert!(
        week["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["me"] == false && p["entry"]["finished"] == "검토")
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn leaders_speak_first_per_agenda_or_for_three_minutes() -> Result {
    let g = Group::live(false).await?;
    g.post(2, "collect", json!({"revision":2}), 403).await;
    g.post(0, "collect", json!({"revision":2}), 200).await;
    let mut note = json!({"revision":2,"text":"검토 의견"});
    g.post(0, "opinions", note.clone(), 409).await;
    let chat = format!("rooms/{}/messages", g.room);
    g.f.post(&chat, &g.tokens[1], json!({"body":"대기"}), 409)
        .await;
    for i in 2..7 {
        g.post(i, "opinions", note.clone(), 200).await;
    }
    g.post(4, "opinions", note.clone(), 409).await;
    let state = g.load(1).await;
    assert_eq!(state["opinions"]["released"], true);
    assert_eq!(state["opinions"]["waiting"], 0);
    g.post(0, "opinions", note.clone(), 200).await;
    g.post(0, "agenda/next", json!({"revision":2}), 200).await;
    assert!(g.load(1).await["opinions"].is_null());
    g.post(0, "collect", json!({"revision":3}), 200).await;
    note["revision"] = json!(3);
    sqlx::query("UPDATE opinion_windows SET opened_at=now()-interval '181 seconds'")
        .execute(&g.f.pool)
        .await?;
    g.post(1, "opinions", note, 200).await;
    g.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn fixed_agenda_rotating_facilitator_and_special_thresholds() -> Result {
    let f = Fixture::council().await?;
    let mut tokens = Vec::new();
    for i in 0..10 {
        tokens.push(f.sign_in(i).await);
    }
    let room = f.room("전체 광장").await?;
    let path = format!("rooms/{room}/meetings");
    let day = today();
    let mut create = json!({"title":"정기 회의","regular_on":day.to_string(),"agenda":[],"invited":(0..10).map(|n|f.user(n)).collect::<Vec<_>>()});
    f.post(&path, &tokens[0], create.clone(), 409).await;
    f.change(
        "PUT",
        &f.collection("weekly"),
        &tokens[0],
        schedule(day),
        "schedule",
        200,
    )
    .await;
    let v = f.post(&path, &tokens[0], create.clone(), 200).await;
    let g = Group {
        room,
        tokens,
        f,
        url: format!("meetings/{}", text(&v["id"])),
    };
    for i in 1..10 {
        g.post(i, "join", json!({"consent":false}), 200).await;
    }
    let initial = g.load(0).await;
    let previous = initial["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == initial["facilitator"])
        .unwrap();
    sqlx::query("INSERT INTO meetings(org_id,term_id,room_id,host,title,agenda,phase,started_at,ended_at)
        SELECT org_id,term_id,room_id,$1,'이전 회의',ARRAY['준비'],'draft',now()-n*interval '1 day',now()-n*interval '1 day'
        FROM meetings CROSS JOIN generate_series(1,2) n WHERE phase='lobby'")
        .bind(text(&previous["id"]).parse::<Uuid>()?).execute(&g.f.pool).await?;
    let before = g.load(0).await;
    assert_ne!(initial["facilitator"], before["facilitator"]);
    assert!(text(&before["rotation_note"]).contains(text(&before["facilitator"])));
    assert_eq!(before["late"], false);
    let host = before["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == before["facilitator"])
        .unwrap();
    let h = (0..10).find(|&i| g.f.user(i) == host["id"]).unwrap();
    g.post(0, "start", json!({"revision":1}), 200).await;
    let m = g.load(h).await;
    assert_eq!(m["host"], true);
    assert_eq!(m["agenda"].as_array().unwrap().len(), 5);
    assert!(text(&m["briefing"][3]).contains("예산 집행률"));
    g.post(h, "end", json!({"revision":2}), 409).await;
    let mut poll = json!({"revision":2,"title":"개정안","secret":true,"options":["찬성","반대"],"deadline":now()+3600,"rule":"charter"});
    g.post(h, "votes", poll.clone(), 400).await;
    poll["secret"] = json!(false);
    for n in 0..3 {
        if n == 2 {
            poll["rule"] = json!("duty");
            g.post(h, "votes", poll.clone(), 400).await;
            poll["excluded"] = json!([g.f.user(9)]);
        }
        g.post(h, "votes", poll.clone(), 200).await;
        let page = g.load(h).await;
        let vote = format!("votes/{}", text(&page["polls"][n]["id"]));
        for i in 0..10 {
            let yes = match n {
                0 => i >= 2,
                1 => i < 8,
                _ => i < 6,
            };
            g.f.post(
                &format!("{vote}/ballots"),
                &g.tokens[i],
                json!({"choice":if yes{0}else{1}}),
                if n == 2 && i == 9 { 403 } else { 200 },
            )
            .await;
        }
        g.f.post(&format!("{vote}/close"), &g.tokens[h], json!({}), 200)
            .await;
        assert!(
            text(&g.load(h).await["polls"][n]["result"]).contains(if n == 0 {
                "부결"
            } else {
                "가결"
            })
        );
    }
    for revision in 2..6 {
        g.post(h, "agenda/next", json!({"revision":revision}), 200)
            .await;
    }
    g.post(h, "end", json!({"revision":6}), 200).await;
    let notes = vec![json!({"discussion":"점검","decision":"이행"}); 5];
    g.post(
        h,
        "minutes",
        json!({"revision":7,"notes":notes,"tasks":[]}),
        200,
    )
    .await;
    for i in 0..10 {
        g.post(i, "confirm", json!({"revision":8}), 200).await;
    }
    let done = g.load(0).await;
    assert_eq!(done["phase"], "done");
    let body: String = sqlx::query_scalar("SELECT body FROM official_records WHERE id=$1")
        .bind(text(&done["record_id"]).parse::<Uuid>()?)
        .fetch_one(&g.f.pool)
        .await?;
    assert!(
        body.contains(text(&m["briefing"][3]))
            && body.contains("직무 조정 당사자")
            && body.contains("부결")
    );
    create["title"] = json!("중복");
    g.f.post(&path, &g.tokens[0], create, 409).await;
    g.f.finish().await
}
