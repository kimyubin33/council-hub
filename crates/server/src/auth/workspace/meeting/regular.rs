use super::*;
pub(super) const AGENDA: [&str; 5] = [
    "지난 회의에서 정한 일의 진행 확인",
    "분담 불균형 점검",
    "기한을 넘긴 일",
    "수입·지출과 예산 집행률, 미확인 증빙",
    "외부 보고 결과",
];

pub(super) async fn slot(a: &mut Actor, room: Uuid) -> AuthResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT w.regular_on::text FROM council_weeks w JOIN rooms r ON r.org_id=w.org_id AND r.term_id=w.term_id
        JOIN terms t ON t.org_id=w.org_id AND t.id=w.term_id
        WHERE r.id=$1 AND r.kind='plaza' AND (now() AT TIME ZONE 'Asia/Seoul')::date BETWEEN monday AND sunday
        AND w.regular_on BETWEEN t.starts_on AND t.ends_on AND NOT EXISTS(
         SELECT FROM meetings m WHERE m.org_id=w.org_id AND m.term_id=w.term_id AND m.regular_on=w.regular_on AND m.phase NOT IN ('lobby','cancelled'))")
        .bind(room).fetch_optional(&mut *a.tx).await?)
}

// Rotate among actual participants. The last two convened meetings also
// count, so a recurring facilitator always yields to another available seat.
pub(super) async fn next_host(db: &mut PgConnection, term: Uuid, ids: &[Uuid]) -> AuthResult<Uuid> {
    sqlx::query_scalar("WITH past AS (SELECT host,started_at,row_number() OVER(ORDER BY started_at DESC,id DESC) AS n
        FROM meetings WHERE term_id=$1 AND started_at IS NOT NULL)
        SELECT u.id FROM users u LEFT JOIN past p ON p.host=u.id WHERE u.id=ANY($2)
        GROUP BY u.id ORDER BY count(*) FILTER(WHERE n<=2)=2, max(p.started_at) NULLS FIRST,u.name,u.id LIMIT 1")
        .bind(term).bind(ids).fetch_optional(db).await?.ok_or(CONFLICT)
}

pub(super) async fn prepare(a: &mut Actor, m: &Meeting, online: &[Uuid]) -> AuthResult<()> {
    let Some(day) = m.regular_on.as_deref() else {
        return Ok(());
    };
    if slot(a, m.room_id).await?.as_deref() != Some(day) {
        return Err(CONFLICT);
    }
    let host = next_host(&mut a.tx, m.term_id, online).await?;
    let work: Value = sqlx::query_scalar(include_str!("../hub/workload.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(false)
        .fetch_one(&mut *a.tx)
        .await?;
    let names = work["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["unbalanced"] == true)
        .filter_map(|v| v["name"].as_str())
        .collect::<Vec<_>>();
    let summary = if work["paused"] == true {
        "시험 기간 · 분담 점검 중지".to_owned()
    } else if names.is_empty() {
        "최근 4주 분담 불균형 없음".to_owned()
    } else {
        format!("최근 4주 분담 점검 대상 · {}", names.join(", "))
    };
    let brief: Vec<String> = sqlx::query_scalar(include_str!("briefing.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(summary)
        .fetch_one(&mut *a.tx)
        .await?;
    let mut final_brief = m.briefing.clone();
    let start = m
        .agenda
        .iter()
        .position(|title| title == AGENDA[0])
        .ok_or(CONFLICT)?;
    final_brief.resize(final_brief.len().max(start + 5), String::new());
    final_brief[start..start + 5].clone_from_slice(&brief);
    sqlx::query("UPDATE meetings SET host=$2,briefing=$3 WHERE id=$1")
        .bind(m.id)
        .bind(host)
        .bind(final_brief)
        .execute(&mut *a.tx)
        .await?;
    Ok(())
}

pub(super) async fn opinions(
    db: &mut PgConnection,
    id: Uuid,
    pos: i32,
    user: Uuid,
) -> AuthResult<Option<Value>> {
    Ok(sqlx::query_scalar("WITH people AS (
        SELECT p.user_id,p.name,p.seat_role IN ('PRESIDENT','VICE_PRESIDENT') executive,o.body,o.posted_at
        FROM meeting_members p LEFT JOIN agenda_opinions o ON o.meeting_id=p.meeting_id AND o.user_id=p.user_id AND o.position=$2
        WHERE p.meeting_id=$1 AND p.attended
    ), stats AS (
        SELECT count(*) FILTER(WHERE NOT executive AND body IS NULL) waiting,
            coalesce(bool_or(user_id=$3 AND body IS NOT NULL),false) sent,
            jsonb_agg(jsonb_build_object('name',name,'text',body) ORDER BY posted_at,user_id) FILTER(WHERE body IS NOT NULL) entries
        FROM people
    ) SELECT jsonb_build_object('waiting',waiting,'sent',sent,'entries',entries,
        'release_at',ceil(extract(epoch FROM opened_at))::bigint+180,
        'released',waiting=0 OR opened_at+interval '3 minutes'<=clock_timestamp())
        FROM opinion_windows,stats WHERE meeting_id=$1 AND position=$2")
        .bind(id).bind(pos).bind(user).fetch_optional(db).await?)
}
pub(super) async fn collect(a: &mut Actor, m: &Meeting, op: &str, b: &Value) -> AuthResult<()> {
    if op == "collect" {
        let n = sqlx::query(
            "INSERT INTO opinion_windows(meeting_id,position) VALUES($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(m.id)
        .bind(m.position)
        .execute(&mut *a.tx)
        .await?
        .rows_affected();
        if n == 0 {
            return Err(CONFLICT);
        }
        return Ok(());
    }
    let state = opinions(&mut a.tx, m.id, m.position, a.member.user_id.into())
        .await?
        .ok_or(CONFLICT)?;
    if state["released"] != true && matches!(a.member.role, Role::President | Role::VicePresident) {
        return Err(CONFLICT);
    }
    let text = nonempty(b["text"].as_str().ok_or(INVALID)?, 500)?;
    let n=sqlx::query("INSERT INTO agenda_opinions(meeting_id,position,user_id,body) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
        .bind(m.id).bind(m.position).bind(a.user()).bind(text).execute(&mut *a.tx).await?.rows_affected();
    if n == 0 {
        return Err(CONFLICT);
    }
    Ok(())
}
pub(super) async fn enrich(
    a: &mut Actor,
    m: &Meeting,
    seats: &[Seat],
    data: &mut Value,
) -> AuthResult<()> {
    let user = a.user();
    data["executive"] = json!(matches!(
        a.member.role,
        Role::President | Role::VicePresident
    ));
    let ids = seats
        .iter()
        .filter(|p| p.online)
        .map(|p| p.id)
        .collect::<Vec<_>>();
    let proposed = m.regular_on.is_some() && m.phase == "lobby" && !ids.is_empty();
    let id = if proposed {
        next_host(&mut a.tx, m.term_id, &ids).await?
    } else {
        m.host
    };
    data["facilitator"] = json!(seats.iter().find(|p| p.id == id).map(|p| p.name.as_str()));
    if m.phase == "lobby" && !ids.is_empty() {
        let repeated:Option<Uuid>=sqlx::query_scalar("SELECT host FROM (SELECT host FROM meetings WHERE term_id=$1 AND started_at IS NOT NULL ORDER BY started_at DESC,id DESC LIMIT 2) p GROUP BY host HAVING count(*)=2")
            .bind(m.term_id).fetch_optional(&mut *a.tx).await?;
        if let Some(previous) = repeated
            && (proposed || previous == m.host)
        {
            let next = next_host(&mut a.tx, m.term_id, &ids).await?;
            let suggestion = seats
                .iter()
                .find(|p| p.id == next && p.id != previous)
                .map_or(
                    "다른 구성원의 접속을 기다리세요.".to_owned(),
                    |p| format!("다음 순번은 {} 님입니다.", p.name),
                );
            data["rotation_note"] = json!(format!(
                "같은 사람이 두 번 연속 회의를 진행했습니다. {suggestion} (세칙 제10조)"
            ));
        }
    }
    if m.phase == "live" {
        data["opinions"] = json!(opinions(&mut a.tx, m.id, m.position, user).await?);
    }
    Ok(())
}
