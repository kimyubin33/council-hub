use super::*;

#[derive(FromRow)]
struct Poll {
    rule: String,
    chairs_yes: bool,
    subject: Option<String>,
    id: Uuid,
    position: i32,
    title: String,
    options: Vec<String>,
    counts: Vec<i32>,
    secret: bool,
    excluded: Vec<Uuid>,
    decision: Option<i32>,
    closed: bool,
    deadline: i64,
    until: String,
}
impl Poll {
    fn label(&self) -> &'static str {
        match self.rule.as_str() {
            "charter" => "헌장 개정 · 8명 이상과 학회장단 두 명 모두 찬성",
            "bylaw" => "세칙 개정 · 6명 이상 찬성",
            "emergency" => "긴급 조치 승인 · 6명 이상 찬성",
            "duty" => "직무 조정 · 당사자 제외 9명 중 6명 이상 찬성",
            _ => "일반 안건 · 참석자 과반",
        }
    }
    fn tie(&self) -> bool {
        self.rule == "general"
            && matches!(self.options.as_slice(), [yes, no, rest @ ..]
            if yes == "찬성" && no == "반대" &&
            (rest.is_empty() || matches!(rest, [abstain] if abstain == "기권")))
            && self.counts[0] > 0
            && self.counts[0] == self.counts[1]
            && self.decision.is_none()
    }
    fn result(&self, attendance: usize) -> String {
        if self.rule != "general" {
            let passed = if self.rule == "charter" {
                self.counts[0] >= 8 && self.chairs_yes
            } else {
                self.counts[0] >= 6
            };
            let status = if passed { "가결" } else { "부결" };
            return format!("{} · {status}", self.label());
        }
        if let Some(i) = self.decision {
            return format!("학회장 결정 · {}", self.options[i as usize]);
        }
        if self.tie() {
            return "찬반 동수 · 학회장 결정 필요".into();
        }
        if let Some((i, _)) = self
            .counts
            .iter()
            .enumerate()
            .find(|(i, c)| (**c as usize) * 2 > attendance && self.options[*i] != "기권")
        {
            return format!("참석 과반 · {}", self.options[i]);
        }
        "참석 과반 미달".to_owned()
    }
}

async fn polls(db: &mut PgConnection, id: Uuid) -> AuthResult<Vec<Poll>> {
    Ok(sqlx::query_as(
        "SELECT v.id,position,title,options,counts,v.secret,excluded,decision,rule,
        (SELECT name FROM meeting_members WHERE meeting_id=v.meeting_id AND user_id=v.subject_id) subject,
        (SELECT count(DISTINCT p.seat_role)=2 FROM vote_participation b
           JOIN meeting_members p USING(meeting_id,user_id)
           WHERE b.vote_id=v.id AND b.selection=0 AND p.seat_role IN ('PRESIDENT','VICE_PRESIDENT')) chairs_yes,
        closes_at<=clock_timestamp() closed,floor(extract(epoch FROM closes_at))::bigint deadline,
        to_char(closes_at AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI:SS') until
        FROM votes v WHERE meeting_id=$1 ORDER BY opened_at,id",
    )
    .bind(id)
    .fetch_all(db)
    .await?)
}

async fn named(db: &mut PgConnection, p: &Poll) -> AuthResult<Vec<String>> {
    if p.secret {
        return Ok(vec![]);
    }
    Ok(sqlx::query_scalar(
        "SELECT m.name||' · '||v.options[b.selection+1] FROM vote_participation b
        JOIN meeting_members m USING(meeting_id,user_id) JOIN votes v ON v.id=b.vote_id
        WHERE b.vote_id=$1 AND NOT b.secret ORDER BY m.name,m.user_id",
    )
    .bind(p.id)
    .fetch_all(db)
    .await?)
}

pub(super) async fn visible(a: &mut Actor, id: Uuid, people: &[Seat]) -> AuthResult<Vec<Value>> {
    let user = a.user();
    let attendance = people.iter().filter(|p| p.attended).count();
    let mut out = vec![];
    for p in polls(&mut a.tx, id).await? {
        let voted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM vote_participation WHERE vote_id=$1 AND user_id=$2)",
        )
        .bind(p.id)
        .bind(user)
        .fetch_one(&mut *a.tx)
        .await?;
        let mut view = json!({"id":p.id,"position":p.position,"title":p.title,"options":p.options,"secret":p.secret,
            "rule":p.rule,"criterion":p.label(),"subject":p.subject,
            "deadline":p.deadline,"until":p.until,"closed":p.closed,"voted":voted,"excluded":p.excluded.contains(&user),
            "total":attendance-p.excluded.len(),"cast":p.counts.iter().sum::<i32>()});
        if p.closed {
            view["counts"] = json!(p.counts);
            view["named"] = json!(named(&mut a.tx, &p).await?);
            view["result"] = json!(p.result(attendance));
            view["tie"] = json!(p.tie());
        }
        out.push(view);
    }
    Ok(out)
}

pub(super) async fn ready(db: &mut PgConnection, m: &Meeting, people: &[Seat]) -> AuthResult<()> {
    for p in polls(db, m.id).await? {
        if !p.closed {
            return Err(CONFLICT);
        }
        if p.tie() {
            let president: Option<Uuid> = sqlx::query_scalar(
                "SELECT user_id FROM current_memberships WHERE term_id=$1 AND role='PRESIDENT'",
            )
            .bind(m.term_id)
            .fetch_optional(&mut *db)
            .await?;
            if people
                .iter()
                .any(|u| u.attended && Some(u.id) == president && !p.excluded.contains(&u.id))
            {
                return Err(CONFLICT);
            }
        }
    }
    Ok(())
}

pub(super) async fn act(
    a: &mut Actor,
    m: &Meeting,
    people: &[Seat],
    op: &str,
    b: &Value,
) -> AuthResult<()> {
    let user = a.user();
    let eligible = people
        .iter()
        .filter(|p| p.attended)
        .map(|p| p.id)
        .collect::<HashSet<_>>();
    if op == "votes" {
        ready(&mut a.tx, m, people).await?;
        queue::check(&mut a.tx, m, Some(b)).await?;
        let title = nonempty(b["title"].as_str().ok_or(INVALID)?, 120)?;
        let options = strings(&b["options"], 2, 8)?;
        let secret = b["secret"].as_bool().ok_or(INVALID)?;
        let deadline = b["deadline"]
            .as_i64()
            .filter(|n| (1..=253402300799).contains(n))
            .ok_or(INVALID)?;
        let excluded: Vec<Uuid> = if b["excluded"].is_null() {
            vec![]
        } else {
            serde_json::from_value(b["excluded"].clone()).map_err(|_| INVALID)?
        };
        if excluded.iter().any(|id| !eligible.contains(id))
            || excluded.iter().collect::<HashSet<_>>().len() != excluded.len()
            || eligible.len() <= excluded.len()
            || (secret && eligible.len() - excluded.len() < 2)
        {
            return Err(INVALID);
        }
        let rule = match b.get("rule") {
            None => "general",
            Some(r) => r.as_str().ok_or(INVALID)?,
        };
        if !matches!(rule, "general" | "bylaw" | "charter" | "emergency" | "duty")
            || (rule == "charter" && secret)
            || (rule == "duty" && excluded.len() != 1)
            || (rule != "general"
                && options != ["찬성", "반대"]
                && options != ["찬성", "반대", "기권"])
            || (rule == "emergency"
                && deadline > time::OffsetDateTime::now_utc().unix_timestamp() + 72 * 3600)
        {
            return Err(INVALID);
        }
        let subject = if rule == "duty" {
            excluded.first().copied()
        } else {
            None
        };
        let vote:Uuid=sqlx::query_scalar("INSERT INTO votes(meeting_id,position,title,options,secret,excluded,counts,closes_at,rule,subject_id)
            SELECT $1,$2,$3,$4,$5,$6,$7,to_timestamp($8::bigint),$9,$10 WHERE to_timestamp($8::bigint)>clock_timestamp() RETURNING id")
            .bind(m.id).bind(m.position).bind(title).bind(&options).bind(secret).bind(excluded).bind(vec![0i32;options.len()]).bind(deadline).bind(rule).bind(subject)
            .fetch_optional(&mut *a.tx).await?.ok_or(INVALID)?;
        return event(a, m, m.position, "vote", Some(vote), title).await;
    }
    let id = Uuid::from(a.target.vote_id.ok_or(INVALID)?);
    let p = polls(&mut a.tx, m.id)
        .await?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(MISSING)?;
    if p.position != m.position {
        return Err(CONFLICT);
    }
    if op == "close" {
        if p.closed || p.counts.iter().sum::<i32>() as usize != eligible.len() - p.excluded.len() {
            return Err(CONFLICT);
        }
        sqlx::query("UPDATE votes SET closes_at=clock_timestamp() WHERE id=$1")
            .bind(id)
            .execute(&mut *a.tx)
            .await?;
        return Ok(());
    }
    if p.excluded.contains(&user) {
        return Err(DENIED);
    }
    let i = b["choice"]
        .as_u64()
        .filter(|n| *n < p.options.len() as u64)
        .ok_or(INVALID)? as i32;
    if op == "decide" {
        if a.member.role != Role::President {
            return Err(DENIED);
        }
        if !p.closed || !p.tie() || i > 1 {
            return Err(CONFLICT);
        }
        sqlx::query("UPDATE votes SET decision=$2,decided_by=$3 WHERE id=$1")
            .bind(id)
            .bind(i)
            .bind(user)
            .execute(&mut *a.tx)
            .await?;
        return Ok(());
    }
    if p.closed {
        return Err(CONFLICT);
    }
    let saved = sqlx::query(
        "INSERT INTO vote_participation(meeting_id,vote_id,user_id,secret,selection)
        VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING",
    )
    .bind(m.id)
    .bind(id)
    .bind(user)
    .bind(p.secret)
    .bind((!p.secret).then_some(i))
    .execute(&mut *a.tx)
    .await?;
    if saved.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    let tally = sqlx::query(
        "UPDATE votes SET counts[$2]=counts[$2]+1 WHERE id=$1 AND closes_at>clock_timestamp()",
    )
    .bind(id)
    .bind(i + 1)
    .execute(&mut *a.tx)
    .await?;
    if tally.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    Ok(())
}

pub(super) async fn summaries(db: &mut PgConnection, id: Uuid, n: usize) -> AuthResult<Vec<Value>> {
    let mut out = vec![];
    for p in polls(db, id).await? {
        if !p.closed {
            return Err(CONFLICT);
        }
        out.push(json!({"agenda":p.position,"title":p.title,"result":p.result(n)}));
    }
    Ok(out)
}

pub(super) async fn report(
    db: &mut PgConnection,
    m: &Meeting,
    n: usize,
) -> AuthResult<Vec<(i32, String)>> {
    let mut lines = vec![];
    for p in polls(db, m.id).await? {
        if !p.closed {
            return Err(CONFLICT);
        }
        let mode = if p.secret { "무기명" } else { "기명" };
        let tally = p
            .options
            .iter()
            .zip(&p.counts)
            .map(|(s, c)| format!("{s} {c}표"))
            .collect::<Vec<_>>()
            .join(" · ");
        let mut line = format!("표결 · {} ({mode})\n{tally}\n{}", p.title, p.result(n));
        if let Some(subject) = &p.subject {
            line += &format!("\n직무 조정 당사자 · {subject} (표결 제외)");
        }
        for ballot in named(db, &p).await? {
            line += &format!("\n  {ballot}");
        }
        lines.push((p.position, line));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(counts: Vec<i32>) -> Poll {
        Poll {
            rule: "general".into(),
            chairs_yes: false,
            subject: None,
            id: Uuid::nil(),
            position: 1,
            title: String::new(),
            options: vec!["찬성".into(), "반대".into(), "기권".into()],
            counts,
            secret: true,
            excluded: vec![],
            decision: None,
            closed: true,
            deadline: 0,
            until: String::new(),
        }
    }
    #[test]
    fn special_votes_use_fixed_denominators_and_never_break_ties() {
        let mut p = sample(vec![5, 5, 0]);
        for rule in ["bylaw", "emergency", "duty"] {
            p.rule = rule.into();
            assert!(!p.tie());
            assert!(p.result(7).contains("부결"));
            p.counts = vec![6, 0, 1];
            assert!(p.result(7).contains("가결"));
            p.counts = vec![5, 5, 0];
        }
        p.rule = "charter".into();
        p.counts = vec![8, 0, 0];
        assert!(p.result(8).contains("부결"));
        p.chairs_yes = true;
        assert!(p.result(8).contains("가결"));
        p.counts[0] = 7;
        assert!(p.result(8).contains("부결"));
    }
    #[test]
    fn abstaining_is_not_an_approval() {
        assert_eq!(sample(vec![3, 1, 3]).result(7), "참석 과반 미달");
        assert_eq!(sample(vec![1, 2, 4]).result(7), "참석 과반 미달");
        assert_eq!(sample(vec![4, 1, 2]).result(7), "참석 과반 · 찬성");
    }
    #[test]
    fn a_custom_alternative_can_win_even_when_yes_and_no_are_tied() {
        let mut p = sample(vec![1, 1, 5]);
        p.options[2] = "다음 회의로 연기".into();
        assert!(!p.tie());
        assert_eq!(p.result(7), "참석 과반 · 다음 회의로 연기");
    }
    #[test]
    fn a_tie_needs_an_explicit_president_decision() {
        let mut p = sample(vec![3, 3, 1]);
        assert!(p.tie());
        p.decision = Some(1);
        assert!(!p.tie());
        assert_eq!(p.result(7), "학회장 결정 · 반대");
        assert!(!sample(vec![0, 0, 7]).tie());
    }
}
