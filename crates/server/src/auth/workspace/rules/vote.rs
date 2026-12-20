use super::*;

pub(in crate::auth::workspace) async fn guard(
    a: &mut Actor,
    meeting: Uuid,
    position: i32,
) -> AuthResult<()> {
    let linked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM rule_agenda WHERE meeting_id=$1 AND position=$2)",
    )
    .bind(meeting)
    .bind(position)
    .fetch_one(&mut *a.tx)
    .await?;
    if linked {
        approval::check_rule_change(a).await?;
    }
    Ok(())
}

#[derive(FromRow)]
struct Ballot {
    id: Uuid,
    article: String,
    previous: String,
    proposed: String,
    vote: Uuid,
    yes: i32,
    chairs: bool,
}
pub(in crate::auth::workspace) async fn settle(
    a: &mut Actor,
    meeting: Uuid,
    position: i32,
) -> AuthResult<()> {
    let (org, term, user) = (a.org(), a.term(), a.user());
    finish(&mut a.tx, org, term, meeting, position, Some(user)).await?;
    Ok(())
}

// Called by the same one-minute worker that confirms overdue minutes. Recheck
// under the chat lock: manual close or next may have already decided the vote.
pub(in crate::auth::workspace) async fn sweep(pool: &sqlx::PgPool) -> AuthResult<()> {
    let due: Vec<(Uuid, Uuid, Uuid, Uuid, i32)> = sqlx::query_as(
        "SELECT s.org_id,s.term_id,s.room_id,s.meeting_id,s.position
         FROM rule_state s JOIN votes v USING(meeting_id,position)
         WHERE s.result IS NULL AND v.closes_at<=clock_timestamp()",
    )
    .fetch_all(pool)
    .await?;
    for (org, term, room, meeting, position) in due {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("chat/{room}"))
            .execute(&mut *tx)
            .await?;
        if finish(&mut tx, org, term, meeting, position, None).await? {
            sqlx::query("INSERT INTO chat_changes(room_id) VALUES($1) ON CONFLICT(room_id) DO UPDATE SET revision=chat_changes.revision+1")
                .bind(room).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}
async fn finish(
    db: &mut sqlx::PgConnection,
    org: Uuid,
    term: Uuid,
    meeting: Uuid,
    position: i32,
    user: Option<Uuid>,
) -> AuthResult<bool> {
    let Some(p)=sqlx::query_as::<_,Ballot>(
        "SELECT s.id,s.article,s.previous,s.proposed,v.id vote,v.counts[1] yes,
         (SELECT count(DISTINCT m.seat_role)=2 FROM vote_participation b JOIN meeting_members m USING(meeting_id,user_id)
             WHERE b.vote_id=v.id AND b.selection=0 AND m.seat_role IN ('PRESIDENT','VICE_PRESIDENT')) chairs
         FROM rule_state s JOIN votes v USING(meeting_id,position)
         WHERE s.meeting_id=$1 AND s.position=$2 AND s.result IS NULL AND s.org_id=$3 AND s.term_id=$4
           AND v.closes_at<=clock_timestamp()")
        .bind(meeting).bind(position).bind(org).bind(term).fetch_optional(&mut *db).await? else{return Ok(false);};
    if approval::acting(db, org, term).await? {
        if user.is_none() {
            return Ok(false);
        }
        return Err(CONFLICT);
    }
    let bylaw = p.article.starts_with("bylaw-");
    let passed = if bylaw {
        p.yes >= 6
    } else {
        p.yes >= 8 && p.chairs
    };
    let result = if passed { "passed" } else { "rejected" };
    sqlx::query("INSERT INTO rule_results(motion,vote_id,result) VALUES($1,$2,$3)")
        .bind(p.id)
        .bind(p.vote)
        .bind(result)
        .execute(&mut *db)
        .await?;
    if passed {
        // Bylaws precede charters on the agenda. Scheduled charter editions
        // build on one another, but remain hidden from current() until KST midnight.
        let last:Option<(i32,String)>=sqlx::query_as("SELECT edition,source FROM rule_versions WHERE org_id=$1 ORDER BY edition DESC LIMIT 1")
            .bind(org).fetch_optional(&mut *db).await?;
        let (edition, source) = match last {
            None if p.article == "adopt" => (1, p.proposed),
            Some((edition, source)) => {
                let b = parse(&source).map_err(|_| INTERNAL)?;
                if b.find(&p.article).is_none_or(|x| x.raw != p.previous) {
                    return Err(CONFLICT);
                }
                (
                    edition + 1,
                    b.replace(&p.article, &p.proposed).map_err(|_| CONFLICT)?,
                )
            }
            _ => return Err(CONFLICT),
        };
        let settings = json!(parse(&source).map_err(|_| INTERNAL)?.settings);
        sqlx::query("INSERT INTO rule_versions(org_id,edition,motion,effective_at,source,sha256,settings)
          SELECT $1,$2,motion,CASE WHEN $3 THEN decided_at ELSE ((decided_at AT TIME ZONE 'Asia/Seoul')::date+1)::timestamp AT TIME ZONE 'Asia/Seoul' END,
          $4,encode(sha256(convert_to($4,'UTF8')),'hex'),$5 FROM rule_results WHERE motion=$6")
          .bind(org).bind(edition).bind(bylaw||edition==1).bind(source).bind(settings).bind(p.id).execute(&mut *db).await?;
    }
    sqlx::query(
        "INSERT INTO audit_log(org_id,term_id,created_by,action,target_type,target_id,after_state)
      VALUES($1,$2,$3,'RULE_RESULT','rule',$4,$5)",
    )
    .bind(org)
    .bind(term)
    .bind(user)
    .bind(p.id)
    .bind(json!({"vote":p.vote,"result":result,"yes":p.yes}))
    .execute(db)
    .await?;
    Ok(true)
}
