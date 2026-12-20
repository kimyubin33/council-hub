use super::*;

async fn members(f: &Fixture, n: usize) -> Vec<String> {
    let mut tokens = vec![];
    for i in 0..n {
        tokens.push(f.sign_in(i).await);
    }
    tokens
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().unwrap()
}
fn item<'a>(v: &'a Value, id: &Value) -> &'a Value {
    rows(&v["items"]).iter().find(|r| r["id"] == *id).unwrap()
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn emergency_requires_two_offices_then_six_distinct_votes_and_expires() -> Result {
    let f = Fixture::council().await?;
    let t = members(&f, 7).await;
    let url = f.collection("council");
    let mut body = json!({"op":"emergency","category":"operations","eligible":true,"title":"천막 보수","body":"강풍으로 고정 장치 교체 필요","amount":100001});
    f.post(&url, &t[2], body.clone(), 403).await;
    f.post(&url, &t[0], body.clone(), 400).await;
    body["amount"] = json!(100000);
    body["category"] = json!("charter");
    f.post(&url, &t[0], body.clone(), 400).await;
    body["category"] = json!("operations");
    let case = f
        .change("POST", &url, &t[0], body.clone(), "proposal", 200)
        .await;
    assert_eq!(
        case,
        f.change("POST", &url, &t[0], body, "proposal", 200).await
    );
    let id = &case["id"];
    assert!(rows(&f.get(&t[3], &url, 200).await["items"]).is_empty());
    let sign = json!({"op":"agree","id":id,"eligible":true});
    f.post(&url, &t[0], sign.clone(), 403).await;
    f.post(&url, &t[2], sign.clone(), 403).await;
    let vote = json!({"op":"ballot","id":id,"yes":true});
    f.post(&url, &t[4], vote.clone(), 409).await;
    f.post(&url, &t[1], sign, 200).await;
    let home = f.get(&t[3], &f.collection("hub"), 200).await;
    assert_eq!(home["council"]["urgent"], 1);
    assert!(home["notices"].to_string().contains("긴급 조치 공지"));
    for token in &t[..6] {
        f.post(&url, token, vote.clone(), 200).await;
    }
    f.post(&url, &t[4], vote, 409).await;
    let all = f.get(&t[6], &url, 200).await;
    let v = item(&all, id);
    assert_eq!(v["yes"], 6);
    assert_eq!(v["voted"], 6);
    for token in &t[2..6] {
        f.post(&url, token, json!({"op":"request","id":id}), 200)
            .await;
    }
    let room = f.room("전체 광장").await?;
    let meeting=f.post(&format!("rooms/{room}/meetings"),&t[0],
        json!({"title":"재논의","agenda":[],"invited":(0..10).map(|i|f.user(i)).collect::<Vec<_>>()}),200).await;
    let path = format!("meetings/{}", text(&meeting["id"]));
    for token in &t[1..] {
        f.post(&format!("{path}/join"), token, json!({"consent":true}), 200)
            .await;
    }
    f.post(&format!("{path}/start"), &t[0], json!({"revision":1}), 200)
        .await;
    let state = f.get(&t[0], &path, 200).await;
    let m = &state["meeting"];
    let mut poll = json!({"revision":2,"title":m["agenda"][0],"rule":"general","options":m["linked"]["options"],"secret":true,"deadline":now()+180});
    f.post(&format!("{path}/votes"), &t[0], poll.clone(), 400)
        .await;
    poll["rule"] = json!("emergency");
    f.post(&format!("{path}/votes"), &t[0], poll, 200).await;
    let after = f.get(&t[0], &path, 200).await;
    let vote = format!("votes/{}", text(&after["meeting"]["polls"][0]["id"]));
    for token in &t {
        f.post(&format!("{vote}/ballots"), token, json!({"choice":1}), 200)
            .await;
    }
    f.post(&format!("{vote}/close"), &t[0], json!({}), 200)
        .await;
    f.post(&format!("{path}/end"), &t[0], json!({"revision":2}), 200)
        .await;
    let board = f.get(&t[6], &url, 200).await;
    assert_eq!(item(&board, id)["outcome"]["counts"], json!([0, 7, 0]));
    f.post(&url, &t[6], json!({"op":"ballot","id":id,"yes":true}), 409)
        .await;
    assert_eq!(
        f.get(&t[0], &f.collection("hub"), 200).await["council"]["urgent"],
        0
    );
    assert!(!v["actions"].to_string().contains("ballot"));
    let expired:Uuid=sqlx::query_scalar("WITH past AS (INSERT INTO council_cases(org_id,term_id,room_id,kind,title,body,author,amount,office,created_at)
      SELECT org_id,term_id,room_id,kind,title,body,author,amount,office,now()-interval '74 hours' FROM council_cases LIMIT 1 RETURNING id)
      INSERT INTO council_actions(item,kind,author,payload,created_at) SELECT id,'agree',$1,'null',now()-interval '73 hours' FROM past RETURNING item")
      .bind(f.user(1).parse::<Uuid>()?).fetch_one(&f.pool).await?;
    f.post(
        &url,
        &t[3],
        json!({"op":"ballot","id":expired,"yes":true}),
        409,
    )
    .await;
    assert_eq!(
        item(&f.get(&t[0], &url, 200).await, &json!(expired))["expired"],
        true
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn reports_rotate_require_both_and_publish_only_confirmed_results() -> Result {
    let f = Fixture::council().await?;
    let t = members(&f, 10).await;
    let url = f.collection("council");
    let board = f.get(&t[0], &url, 200).await;
    let p = &board["pairs"][0];
    let pos = |id: &Value| (0..10).find(|&i| id == f.user(i)).unwrap();
    let h = pos(&p["executive"]);
    let l = pos(&p["leader"]);
    let b = json!({"op":"report","title":"시설 사용","recipient":"학과 사무실","body":"운동장 사용","at":now()+7200,"solo":false,
        "department":p["id"],"leader":p["leader"],"executive":p["executive"]});
    let id = f.post(&url, &t[0], b.clone(), 200).await["id"].clone();
    f.post(&url, &t[0], b, 409).await;
    let next = f.get(&t[0], &url, 200).await;
    assert_ne!(next["pairs"][0]["leader"], p["leader"]);
    assert_ne!(next["pairs"][0]["executive"], p["executive"]);
    let mut result =
        json!({"op":"result","id":id,"sent":"예약","reply":"사용 가능","asked":"신청서 제출"});
    f.post(&url, &t[l], result.clone(), 409).await;
    let past:Uuid=sqlx::query_scalar("INSERT INTO council_cases(org_id,term_id,room_id,kind,title,body,author,recipient,report_at,department_id,executive,leader)
      SELECT org_id,term_id,room_id,kind,title,body,author,recipient,now()-interval '25 hours',department_id,executive,leader FROM council_cases RETURNING id")
      .fetch_one(&f.pool).await?;
    assert!(
        f.get(&t[l], &f.collection("hub"), 200).await["notices"]
            .to_string()
            .contains("보고 결과 기한 초과")
    );
    result["id"] = json!(past);
    f.post(&url, &t[1 - h], result.clone(), 403).await;
    f.post(&url, &t[l], result, 200).await;
    let confirm = json!({"op":"confirm","id":past});
    f.post(&url, &t[l], confirm.clone(), 200).await;
    f.post(&url, &t[l], confirm.clone(), 409).await;
    let count = || {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM official_records WHERE kind='report' AND body LIKE '%신청서 제출%'").fetch_one(&f.pool)
    };
    assert_eq!(count().await?, 0);
    f.post(&url, &t[h], confirm, 200).await;
    assert_eq!(count().await?, 1);
    for _ in 0..3 {
        f.post(&url,&t[4],json!({"op":"report","solo":true,"at":now()-1,"title":"면담","recipient":"교수","body":"갑작스러운 호출","sent":"요청","reply":"허가","asked":"없음"}),200).await;
    }
    let board = f.get(&t[0], &url, 200).await;
    assert_eq!(board["items"][0]["solo_month"], 3);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn message_decisions_preserve_room_grants_and_search_boundary() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let url = f.collection("council");
    let room = f.room("기획부").await?;
    let msg = f
        .post(
            &format!("rooms/{room}/messages"),
            &lead,
            json!({"body":"결정 민감한 준비안"}),
            200,
        )
        .await;
    let mut b =
        json!({"op":"decision","room":room,"source":msg["id"],"version":1,"title":"준비안"});
    f.post(&url, &other, b.clone(), 403).await;
    b["version"] = json!(2);
    f.post(&url, &lead, b.clone(), 409).await;
    b["version"] = json!(1);
    let id = f.post(&url, &lead, b.clone(), 200).await["id"].clone();
    f.post(&url, &lead, b, 409).await;
    f.post(
        &url,
        &lead,
        json!({"op":"correct","id":id,"room":room,"text":"장소 변경"}),
        200,
    )
    .await;
    let q = format!("{}&q=%EA%B2%B0%EC%A0%95", f.collection("find"));
    let found = f.get(&lead, &q, 200).await;
    assert!(
        rows(&found["items"])
            .iter()
            .all(|v| v["kind"] == "decision" || v["record_kind"] == "minutes")
    );
    assert!(rows(&found["items"]).iter().any(|v| v["id"] == id));
    assert!(
        !f.get(&other, &url, 200)
            .await
            .to_string()
            .contains("민감한")
    );
    assert!(!f.get(&other, &q, 200).await.to_string().contains(text(&id)));
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn four_leads_link_requests_and_joint_options_to_the_next_vote() -> Result {
    let f = Fixture::council().await?;
    let t = members(&f, 10).await;
    let url = f.collection("council");
    let issue = f
        .post(
            &url,
            &t[4],
            json!({"op":"joint","title":"대관 장소","body":"공동 행사 장소 선택"}),
            200,
        )
        .await;
    let comment = json!({"op":"comment","id":issue["id"],"text":"체육관 사용"});
    f.post(&url, &t[0], comment.clone(), 200).await;
    f.post(&url, &t[0], comment, 409).await;
    let past:Uuid=sqlx::query_scalar("INSERT INTO council_cases(org_id,term_id,room_id,kind,title,body,author,facilitator,created_at)
      SELECT org_id,term_id,room_id,kind,'체육 행사',body,author,$1,now()-interval '49 hours' FROM council_cases RETURNING id")
      .bind(f.user(4).parse::<Uuid>()?).fetch_one(&f.pool).await?;
    f.post(
        &url,
        &t[0],
        json!({"op":"comment","id":past,"text":"늦음"}),
        409,
    )
    .await;
    let b = json!({"op":"options","id":past,"options":["운동장","체육관"]});
    f.post(&url, &t[1], b.clone(), 403).await;
    f.post(&url, &t[4], b, 200).await;
    let decision = f
        .post(
            &url,
            &t[0],
            json!({"op":"decision","title":"개최일","body":"토요일"}),
            200,
        )
        .await;
    let call = f
        .post(
            &url,
            &t[2],
            json!({"op":"special","title":"임시 회의","body":"우천 대책"}),
            200,
        )
        .await;
    for case in [&call, &decision] {
        let req = json!({"op":"request","id":case["id"]});
        f.post(&url, &t[0], req.clone(), 403).await;
        if case == &decision {
            f.post(&url, &t[2], req.clone(), 200).await;
        }
        f.post(&url, &t[2], req.clone(), 409).await;
        for token in &t[3..6] {
            f.post(&url, token, req.clone(), 200).await;
        }
    }
    let board = f.get(&t[0], &url, 200).await;
    assert_eq!(rows(&item(&board, &call["id"])["candidates"]).len(), 3);
    let path = format!("rooms/{}/meetings", f.room("전체 광장").await?);
    let v=f.post(&path,&t[0],json!({"title":"전체 회의","invited":(0..10).map(|i|f.user(i)).collect::<Vec<_>>(),"agenda":[]}),200).await;
    let m = format!("meetings/{}", text(&v["id"]));
    for token in &t[1..7] {
        f.post(&format!("{m}/join"), token, json!({"consent":true}), 200)
            .await;
    }
    f.post(&format!("{m}/start"), &t[0], json!({"revision":1}), 200)
        .await;
    let data = f.get(&t[0], &m, 200).await;
    let info = &data["meeting"];
    assert_eq!(info["agenda"][0], "재논의 · 개최일");
    assert_eq!(info["agenda"][2], "공동 과제 · 체육 행사");
    assert_eq!(info["linked"]["kind"], "decision");
    f.post(
        &format!("{m}/agenda/next"),
        &t[0],
        json!({"revision":2}),
        409,
    )
    .await;
    let vote = json!({"revision":2,"title":info["agenda"][0],"rule":"general","secret":true,"deadline":now()+60,"options":info["linked"]["options"]});
    f.post(&format!("{m}/votes"), &t[0], vote.clone(), 200)
        .await;
    let state = f.get(&t[0], &m, 200).await;
    let poll = format!("votes/{}", text(&state["meeting"]["polls"][0]["id"]));
    for token in &t[..7] {
        f.post(&format!("{poll}/ballots"), token, json!({"choice":0}), 200)
            .await;
    }
    f.post(&format!("{poll}/close"), &t[0], json!({}), 200)
        .await;
    f.post(&format!("{m}/votes"), &t[0], vote, 409).await;
    for revision in [2, 3] {
        f.post(
            &format!("{m}/agenda/next"),
            &t[0],
            json!({"revision":revision}),
            200,
        )
        .await;
    }
    assert_eq!(
        f.get(&t[0], &m, 200).await["meeting"]["linked"]["options"],
        json!(["운동장", "체육관"])
    );
    f.finish().await
}
