use super::*;
pub(super) async fn pairs(a: &mut Actor) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar(include_str!("pairs.sql"))
        .bind(a.org())
        .bind(a.term())
        .fetch_all(&mut *a.tx)
        .await?)
}
pub(super) async fn schedule(a: &mut Actor, room: Uuid, b: &Value) -> AuthResult<Uuid> {
    let at = OffsetDateTime::from_unix_timestamp(b["at"].as_i64().ok_or(INVALID)?)
        .map_err(|_| INVALID)?;
    let solo = b["solo"].as_bool().ok_or(INVALID)?;
    let valid: bool = sqlx::query_scalar(
        "SELECT ($1::timestamptz AT TIME ZONE 'Asia/Seoul')::date BETWEEN starts_on AND ends_on
      AND (($1<=clock_timestamp())=$2) FROM terms WHERE id=$3 AND org_id=$4",
    )
    .bind(at)
    .bind(solo)
    .bind(a.term())
    .bind(a.org())
    .fetch_one(&mut *a.tx)
    .await?;
    if !valid {
        return Err(INVALID);
    }
    let (dept, executive, leader) = if solo {
        if office(a) == "LEAD" {
            (a.member.department_id.map(Uuid::from), None, Some(a.user()))
        } else {
            (None, Some(a.user()), None)
        }
    } else {
        let dept = uuid(b, "department")?;
        if office(a) == "LEAD" && a.member.department_id.map(Uuid::from) != Some(dept) {
            return Err(DENIED);
        }
        let exec = uuid(b, "executive")?;
        let lead = uuid(b, "leader")?;
        if !pairs(a).await?.iter().any(|p| {
            p["id"] == b["department"]
                && p["executive"] == b["executive"]
                && p["leader"] == b["leader"]
        }) {
            return Err(CONFLICT);
        }
        (Some(dept), Some(exec), Some(lead))
    };
    let hours = rules::settings(a).await?["report_hours"]
        .as_i64()
        .unwrap_or(24) as i32;
    let id=sqlx::query_scalar("INSERT INTO council_cases(org_id,term_id,room_id,kind,title,body,author,recipient,report_at,solo,department_id,executive,leader,report_hours)
      VALUES($1,$2,$3,'report',$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) RETURNING id")
      .bind(a.org()).bind(a.term()).bind(room).bind(field(b,"title",100)?).bind(field(b,"body",2000)?)
      .bind(a.user()).bind(field(b,"recipient",120)?).bind(at).bind(solo).bind(dept).bind(executive).bind(leader).bind(hours)
      .fetch_one(&mut *a.tx).await?;
    if solo {
        append(a, id, "result", result(b)?).await?;
        append(a, id, "confirm", Value::Null).await?;
    }
    publish(a, id, solo).await?;
    Ok(id)
}
fn result(b: &Value) -> AuthResult<Value> {
    Ok(
        json!({"sent":field(b,"sent",1500)?,"reply":field(b,"reply",1500)?,"asked":field(b,"asked",1500)?}),
    )
}
pub(super) async fn finish(a: &mut Actor, id: Uuid, op: &str, b: &Value) -> AuthResult<()> {
    let (permitted,due,posted,confirmed):(bool,bool,bool,i64)=sqlx::query_as("SELECT NOT solo AND $2 IN(executive,leader),
        report_at<=clock_timestamp(),result_at IS NOT NULL,confirmed FROM council_state WHERE id=$1")
        .bind(id).bind(a.user()).fetch_one(&mut *a.tx).await?;
    if !permitted {
        return Err(DENIED);
    }
    if !due || (op == "result") == posted {
        return Err(CONFLICT);
    }
    if op == "result" {
        return append(a, id, op, result(b)?).await;
    }
    append(a, id, op, Value::Null).await?;
    if confirmed == 1 {
        publish(a, id, true).await?;
    }
    Ok(())
}
async fn publish(a: &mut Actor, id: Uuid, done: bool) -> AuthResult<()> {
    sqlx::query("INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,created_by,published_at)
      SELECT c.org_id,c.term_id,c.room_id,'report',CASE WHEN $2 THEN 'Reported' ELSE 'Scheduled' END,
        (CASE WHEN c.solo THEN '단독 보고 · ' WHEN $2 THEN '보고 결과 · ' ELSE '보고 예정 · ' END)||c.title,
        concat_ws(chr(10),'상대 · '||c.recipient,'일시 · '||to_char(c.report_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
          '보고자 · '||concat_ws(' · ',e.name,l.name),c.body,'전한 내용 · '||(r.payload->>'sent'),
          '들은 답 · '||(r.payload->>'reply'),'받은 요청 · '||(r.payload->>'asked'),
          CASE WHEN $2 AND NOT c.solo THEN '보고자 두 명 확인 완료' END),$3,clock_timestamp()
      FROM council_cases c LEFT JOIN users e ON e.id=c.executive LEFT JOIN users l ON l.id=c.leader
      LEFT JOIN council_actions r ON r.item=c.id AND r.kind='result' WHERE c.id=$1")
      .bind(id).bind(done).bind(a.user()).execute(&mut *a.tx).await?;
    Ok(())
}
