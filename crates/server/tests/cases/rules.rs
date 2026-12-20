use super::*;
use core_types::rules::{DRAFT, parse};

fn proposal(edition: i32, article: &str, raw: &str) -> Value {
    json!({"op":"propose","article":article,"edition":edition,"text":raw,"reason":"절차를 명확히 합니다"})
}
async fn start(f: &Fixture, t: &[String]) -> Result<String> {
    let path = format!("rooms/{}/meetings", f.room("전체 광장").await?);
    let v=f.post(&path,&t[0],json!({"title":"규율 의결","invited":(0..10).map(|i|f.user(i)).collect::<Vec<_>>(),"agenda":[]}),200).await;
    let m = format!("meetings/{}", text(&v["id"]));
    for token in &t[1..] {
        f.post(&format!("{m}/join"), token, json!({"consent":true}), 200)
            .await;
    }
    f.post(&format!("{m}/start"), &t[0], json!({"revision":1}), 200)
        .await;
    Ok(m)
}
async fn ballot(f: &Fixture, t: &[String], m: &str, rule: &str, yes: usize, vice: bool) {
    let data = f.get(&t[0], m, 200).await;
    let info = &data["meeting"];
    let i = info["position"].as_u64().unwrap() as usize - 1;
    assert_eq!(info["linked"]["kind"], "rule");
    assert_eq!(info["linked"]["rule"], rule);
    let mut vote = json!({"revision":info["revision"],"title":info["agenda"][i],"rule":rule,"secret":true,"deadline":now()+90,"options":info["linked"]["options"]});
    if rule == "charter" {
        f.post(&format!("{m}/votes"), &t[0], vote.clone(), 400)
            .await;
        vote["secret"] = json!(false);
    }
    f.post(&format!("{m}/votes"), &t[0], vote, 200).await;
    let data = f.get(&t[0], m, 200).await;
    let poll = format!("votes/{}", text(&data["meeting"]["polls"][i]["id"]));
    for (n, token) in t.iter().enumerate() {
        f.post(
            &format!("{poll}/ballots"),
            token,
            json!({"choice":usize::from(n>=yes||(!vice&&n==1))}),
            200,
        )
        .await;
    }
    if rule == "bylaw" {
        sqlx::query("UPDATE votes SET closes_at=clock_timestamp() WHERE id=$1")
            .bind(
                text(&data["meeting"]["polls"][i]["id"])
                    .parse::<Uuid>()
                    .unwrap(),
            )
            .execute(&f.pool)
            .await
            .unwrap();
        for _ in 0..2 {
            server::sweep_minutes(&f.pool).await.unwrap();
        }
        let current = f.get(&t[0], &f.collection("rules"), 200).await;
        assert_eq!(current["current"]["edition"], 2);
    } else {
        f.post(&format!("{poll}/close"), &t[0], json!({}), 200)
            .await;
    }
    let op = if info["agenda"].as_array().unwrap().len() == i + 1 {
        "end"
    } else {
        "agenda/next"
    };
    f.post(
        &format!("{m}/{op}"),
        &t[0],
        json!({"revision":info["revision"]}),
        200,
    )
    .await;
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn adoption_and_independent_amendments_require_real_votes() -> Result {
    let f = Fixture::council().await?;
    let mut t = vec![];
    for i in 0..9 {
        t.push(f.sign_in(i).await);
    }
    let path = f.collection("rules");
    let adopt = proposal(0, "adopt", DRAFT);
    f.post(
        &path,
        &t[0],
        proposal(0, "adopt", "**제1조** 잘못된 파일"),
        400,
    )
    .await;
    let receipt = f
        .change("POST", &path, &t[0], adopt.clone(), "same-request", 200)
        .await;
    assert_eq!(
        receipt,
        f.change("POST", &path, &t[0], adopt.clone(), "same-request", 200)
            .await
    );
    f.post(&path, &t[1], adopt.clone(), 409).await;
    let data = f.get(&t[4], &path, 200).await;
    assert_eq!(data["current"]["edition"], 0);
    assert_eq!(data["items"][0]["status"], "ready");
    let notice: Uuid = sqlx::query_scalar("SELECT message_id FROM rule_notices")
        .fetch_one(&f.pool)
        .await?;
    f.change(
        "DELETE",
        &format!("messages/{notice}"),
        &t[0],
        json!({"version":1}),
        "remove-notice",
        403,
    )
    .await;
    let m = start(&f, &t).await?;
    f.post(&format!("{m}/end"), &t[0], json!({"revision":2}), 409)
        .await;
    ballot(&f, &t, &m, "charter", 8, true).await;
    let h = f.get(&t[0], &path, 200).await;
    assert_eq!(h["current"]["source"], DRAFT);
    assert_eq!(text(&h["current"]["hash"]).len(), 64);
    f.post(&path, &t[0], adopt, 409).await;
    let b = parse(DRAFT)?;
    let article = b
        .find("bylaw-12")
        .unwrap()
        .raw
        .replace("등록 후 48시간", "등록 후 36시간");
    f.post(&path, &t[4], proposal(1, "bylaw-12", DRAFT), 400)
        .await;
    f.post(&path, &t[4], proposal(1, "bylaw-12", &article), 200)
        .await;
    let charter = b
        .find("charter-1")
        .unwrap()
        .raw
        .replace("방법을", "구체적인 방법을");
    let r = f
        .post(&path, &t[2], proposal(1, "charter-1", &charter), 200)
        .await;
    let sign = json!({"op":"sign","id":r["id"]});
    f.post(&path, &t[2], sign.clone(), 409).await;
    for token in &t[3..5] {
        f.post(&path, token, sign.clone(), 200).await;
    }
    assert_eq!(f.get(&t[0], &path, 200).await["items"][0]["status"], "sign");
    f.post(&path, &t[5], sign, 200).await;
    let h = f.get(&t[0], &path, 200).await;
    assert_eq!(h["items"][0]["status"], "notice");
    assert!(h["items"][1]["changes"].to_string().contains("36시간"));
    let days: Vec<i32> = sqlx::query_scalar(
        "SELECT extract(day FROM ready_at-published_at)::int FROM rule_notices ORDER BY ready_at",
    )
    .fetch_all(&f.pool)
    .await?;
    assert_eq!(days, [0, 3, 7]);
    let room = format!("rooms/{}/meetings", f.room("전체 광장").await?);
    f.post(&room,&t[0],json!({"title":"공고 중","invited":(0..10).map(|i|f.user(i)).collect::<Vec<_>>(),"agenda":[]}),400).await;
    // Only the test schema owner may move the fixture clock.
    sqlx::raw_sql("ALTER TABLE rule_notices DISABLE TRIGGER retain_rule_notices;
      UPDATE rule_notices SET ready_at=ready_at-interval '8 days',published_at=published_at-interval '8 days';
      ALTER TABLE rule_notices ENABLE TRIGGER retain_rule_notices;").execute(&f.pool).await?;
    let m = start(&f, &t).await?;
    ballot(&f, &t, &m, "bylaw", 6, true).await;
    ballot(&f, &t, &m, "charter", 8, true).await;
    let h = f.get(&t[0], &path, 200).await;
    assert_eq!(h["items"][0]["status"], "scheduled");
    assert_eq!(h["items"][0]["edition"], 3);
    assert_eq!(h["current"]["edition"], 2);
    assert_eq!(h["current"]["settings"]["opinion_hours"], 36);
    assert!(text(&h["current"]["source"]).contains("공동 과제 의견 기한 | 36시간"));
    assert!(!text(&h["current"]["source"]).contains(&charter));
    assert_eq!(h["items"][1]["counts"], json!([6, 3, 0]));
    assert!(h["items"][1]["names"].is_null());
    let latest: String = sqlx::query_scalar("SELECT source FROM rule_versions WHERE edition=3")
        .fetch_one(&f.pool)
        .await?;
    assert!(latest.contains(&charter) && latest.contains(&article));
    assert!(
        sqlx::query("DELETE FROM rule_versions")
            .execute(&f.pool)
            .await
            .is_err()
    );
    f.post(
        &f.collection("council"),
        &t[4],
        json!({"op":"joint","title":"기한 확인","body":"개정된 조항"}),
        200,
    )
    .await;
    let duration: i32 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM due_at-created_at)/3600)::int FROM council_state",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(duration, 36);
    let appoint = json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+3600});
    let entry = f
        .post(&f.collection("delegations"), &t[0], appoint, 200)
        .await;
    assert_eq!(entry["status"], "Active");
    f.post(
        &path,
        &t[4],
        proposal(2, "bylaw-12", &article.replace("36시간", "30시간")),
        409,
    )
    .await;
    f.finish().await
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn eight_yes_without_the_vice_president_cannot_adopt() -> Result {
    let f = Fixture::council().await?;
    let mut t = vec![];
    for i in 0..9 {
        t.push(f.sign_in(i).await);
    }
    let path = f.collection("rules");
    let body = proposal(0, "adopt", DRAFT);
    let r = f.post(&path, &t[4], body.clone(), 200).await;
    let cancel = json!({"op":"withdraw","id":r["id"]});
    f.post(&path, &t[0], cancel.clone(), 403).await;
    f.post(&path, &t[4], cancel, 200).await;
    f.post(&path, &t[4], body, 200).await;
    let m = start(&f, &t).await?;
    ballot(&f, &t, &m, "charter", 9, false).await;
    let h = f.get(&t[0], &path, 200).await;
    assert_eq!(h["items"][0]["counts"], json!([8, 1, 0]));
    assert_eq!(h["items"][0]["status"], "rejected");
    assert_eq!(h["current"]["edition"], 0);
    f.finish().await
}
