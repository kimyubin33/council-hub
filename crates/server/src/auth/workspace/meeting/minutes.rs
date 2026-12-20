use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    discussion: String,
    decision: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    title: String,
    owner: Uuid,
    // Pre-migration minutes can still be confirmed without inventing names.
    backup: Option<Uuid>,
    weight: Option<i16>,
    due: String,
}

fn date(s: &str) -> AuthResult<time::Date> {
    if s.len() != 10 || !s.is_ascii() || &s[4..5] != "-" || &s[7..8] != "-" {
        return Err(INVALID);
    }
    let y: i32 = s[..4].parse().map_err(|_| INVALID)?;
    let m: u8 = s[5..7].parse().map_err(|_| INVALID)?;
    let d: u8 = s[8..].parse().map_err(|_| INVALID)?;
    if y < 1 {
        return Err(INVALID);
    }
    time::Date::from_calendar_date(y, m.try_into().map_err(|_| INVALID)?, d).map_err(|_| INVALID)
}

pub(super) async fn latest(db: &mut PgConnection, id: Uuid, n: i32) -> AuthResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object('notes',notes,'tasks',tasks)
        FROM minutes_versions WHERE meeting_id=$1 AND revision=$2",
    )
    .bind(id)
    .bind(n)
    .fetch_one(db)
    .await?)
}

pub(super) async fn post(a: &mut Actor, m: &Meeting, people: &[Seat], b: &Value) -> AuthResult<()> {
    let notes: Vec<Note> = serde_json::from_value(b["notes"].clone()).map_err(|_| INVALID)?;
    let tasks: Vec<Task> = serde_json::from_value(b["tasks"].clone()).map_err(|_| INVALID)?;
    if notes.len() != m.agenda.len() || tasks.len() > 40 {
        return Err(INVALID);
    }
    for note in &notes {
        nonempty(&note.discussion, 2000)?;
        nonempty(&note.decision, 1000)?;
    }
    for task in &tasks {
        nonempty(&task.title, 160)?;
        date(&task.due)?;
        let backup = task.backup.ok_or(INVALID)?;
        if backup == task.owner
            || !matches!(task.weight, Some(1 | 2 | 3 | 5))
            || ![task.owner, backup]
                .iter()
                .all(|&id| people.iter().any(|p| p.attended && p.id == id))
        {
            return Err(INVALID);
        }
    }
    let updated = sqlx::query(
        "UPDATE meetings SET phase='review',revision=revision+1,posted_at=clock_timestamp()
        WHERE id=$1 AND (posted_at IS NULL OR posted_at>clock_timestamp()-interval '72 hours')",
    )
    .bind(m.id)
    .execute(&mut *a.tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    sqlx::query(
        "INSERT INTO minutes_versions(meeting_id,revision,notes,tasks) VALUES($1,$2,$3,$4)",
    )
    .bind(m.id)
    .bind(m.revision + 1)
    .bind(json!(notes))
    .bind(json!(tasks))
    .execute(&mut *a.tx)
    .await?;
    sqlx::query("UPDATE meeting_members SET confirmed_at=NULL,deemed=false WHERE meeting_id=$1")
        .bind(m.id)
        .execute(&mut *a.tx)
        .await?;
    Ok(())
}

pub(super) async fn confirm(a: &mut Actor, m: &Meeting) -> AuthResult<()> {
    let result = sqlx::query(
        "UPDATE meeting_members p SET confirmed_at=clock_timestamp()
        FROM meetings m WHERE m.id=p.meeting_id AND m.id=$1 AND p.user_id=$2 AND p.attended
        AND p.confirmed_at IS NULL AND m.posted_at>clock_timestamp()-interval '72 hours'",
    )
    .bind(m.id)
    .bind(a.user())
    .execute(&mut *a.tx)
    .await?;
    if result.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    finalize(&mut a.tx, m).await
}

async fn finalize(db: &mut PgConnection, m: &Meeting) -> AuthResult<()> {
    let all = seats(db, m.id).await?;
    let people = all.iter().filter(|p| p.attended).collect::<Vec<_>>();
    if people.len() < QUORUM || people.iter().any(|p| !p.confirmed) {
        return Ok(());
    }
    let data = latest(db, m.id, m.revision).await?;
    let notes: Vec<Note> = serde_json::from_value(data["notes"].clone()).map_err(|_| INTERNAL)?;
    let tasks: Vec<Task> = serde_json::from_value(data["tasks"].clone()).map_err(|_| INTERNAL)?;
    let voters = people
        .iter()
        .map(|p| {
            if p.deemed {
                format!("{}(기한 경과)", p.name)
            } else {
                p.name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let report = votes::report(db, m, people.len()).await?;
    let facilitator = people
        .iter()
        .find(|p| p.id == m.host)
        .map(|p| p.name.as_str())
        .unwrap_or_default();
    let mut body = format!(
        "{} ~ {} · 참석 {}명\n{}\n",
        m.started.as_deref().ok_or(INTERNAL)?,
        m.ended.as_deref().ok_or(INTERNAL)?,
        people.len(),
        voters
    );
    if m.regular_on.is_some() {
        body += &format!("정기 회의 진행 · {facilitator}\n");
    }
    for (i, (title, note)) in m.agenda.iter().zip(notes).enumerate() {
        body += &format!(
            "\n{}. {title}\n논의 요지 · {}\n결정 사항 · {}\n",
            i + 1,
            note.discussion,
            note.decision
        );
        if let Some(brief) = m.briefing.get(i) {
            body += &format!("개회 당시 · {brief}\n");
        }
        for (_, line) in report.iter().filter(|(pos, _)| *pos == i as i32 + 1) {
            body += &format!("{line}\n");
        }
    }
    if !tasks.is_empty() {
        body += "\n정해진 일\n";
    }
    for t in &tasks {
        let name = &people
            .iter()
            .find(|p| p.id == t.owner)
            .ok_or(INTERNAL)?
            .name;
        if let (Some(backup), Some(weight)) = (t.backup, t.weight) {
            let other = &people.iter().find(|p| p.id == backup).ok_or(INTERNAL)?.name;
            body += &format!(
                "• {} · 담당 {name} · 부담당 {other} · 무게 {weight} · {}\n",
                t.title, t.due
            );
        } else {
            body += &format!("• {} · {name} · {}\n", t.title, t.due);
        }
    }
    let record:Uuid=sqlx::query_scalar("INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,published_at,created_by)
        VALUES($1,$2,$3,'minutes','Confirmed',$4,$5,clock_timestamp(),$6) RETURNING id")
        .bind(m.org_id).bind(m.term_id).bind(m.room_id).bind(format!("{} 회의록",m.title)).bind(body).bind(m.host)
        .fetch_one(&mut *db).await?;
    for (i, t) in tasks.iter().enumerate() {
        sqlx::query(
            "INSERT INTO meeting_tasks(meeting_id,record_id,ordinal,title,owner_id,due_on,backup_id,weight)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(m.id)
        .bind(record)
        .bind(i as i32 + 1)
        .bind(&t.title)
        .bind(t.owner)
        .bind(date(&t.due)?)
        .bind(t.backup)
        .bind(t.weight)
        .execute(&mut *db)
        .await?;
    }
    sqlx::query("UPDATE meetings SET phase='done',record_id=$2 WHERE id=$1")
        .bind(m.id)
        .bind(record)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO audit_log(org_id,term_id,action,target_type,target_id,after_state)
        VALUES($1,$2,'MINUTES_PUBLISHED','meeting',$3,$4)").bind(m.org_id).bind(m.term_id).bind(m.id)
        .bind(json!({"record":record,"revision":m.revision,"tasks":tasks.len(),"deemed":people.iter().filter(|p|p.deemed).count()}))
        .execute(&mut *db).await?;
    Ok(())
}

// A restart picks up overdue confirmations. Recheck the phase and deadline
// under the same room lock as a manual confirmation or corrected revision.
pub async fn sweep_minutes(pool: &PgPool) -> Result<(), HttpError> {
    rules::sweep(pool).await?;
    let due: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT room_id,id FROM meetings
        WHERE phase='review' AND posted_at<=clock_timestamp()-interval '72 hours'",
    )
    .fetch_all(pool)
    .await?;
    for (room, id) in due {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("chat/{room}"))
            .execute(&mut *tx)
            .await?;
        let r = sqlx::query(
            "UPDATE meeting_members p SET confirmed_at=m.posted_at+interval '72 hours',deemed=true
            FROM meetings m WHERE m.id=p.meeting_id AND m.id=$1 AND m.phase='review' AND p.attended
            AND p.confirmed_at IS NULL AND m.posted_at<=clock_timestamp()-interval '72 hours'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if r.rows_affected() > 0 {
            let meeting = get(&mut tx, room, id).await?;
            finalize(&mut tx, &meeting).await?;
            sqlx::query("INSERT INTO chat_changes(room_id) VALUES($1) ON CONFLICT(room_id) DO UPDATE SET revision=chat_changes.revision+1")
                .bind(room).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_due_dates_are_real_calendar_dates() {
        assert!(date("2028-02-29").is_ok());
        for v in [
            "2026-02-29",
            "2026-13-00",
            "2027-1-02",
            "0000-01-01",
            "이상한 값",
        ] {
            assert!(date(v).is_err());
        }
    }
}
