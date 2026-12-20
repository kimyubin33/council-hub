use super::*;

#[derive(FromRow)]
pub(super) struct Topic {
    id: Uuid,
    kind: String,
    pub title: String,
    details: String,
}
impl Topic {
    fn first(&self) -> bool {
        matches!(self.kind.as_str(), "decision" | "emergency")
    }
}
pub(super) async fn pending(a: &mut Actor, room: Uuid) -> AuthResult<Vec<Topic>> {
    let mut topics:Vec<Topic>=sqlx::query_as("SELECT c.id,c.kind,
        (CASE c.kind WHEN 'joint' THEN '공동 과제 · ' WHEN 'special' THEN '임시 회의 · ' ELSE '재논의 · ' END)||
           CASE WHEN r.kind='plaza' THEN c.title ELSE '방 결정 '||right(c.id::text,8) END AS title,
        CASE WHEN r.kind<>'plaza' THEN '이 방의 결정 목록에서 원문을 확인하세요.' ELSE concat_ws(' / ',c.body,
          (SELECT string_agg('정정 · '||(payload#>>'{}'), ' / ' ORDER BY created_at) FROM council_actions WHERE item=c.id AND kind='correct'),
          CASE WHEN c.kind='emergency' THEN '비용 '||c.amount||'원' END,
          CASE WHEN c.kind='joint' THEN (SELECT '먼저 발언 · '||string_agg(p.name,', ' ORDER BY p.name)
            FROM current_memberships m JOIN users p ON p.id=m.user_id WHERE m.term_id=c.term_id AND m.role NOT IN ('ADMIN','AUDITOR')
            AND NOT EXISTS(SELECT FROM council_actions a WHERE a.item=c.id AND a.kind='comment' AND a.author=p.id)) END) END AS details
        FROM council_state c JOIN rooms r ON r.id=c.room_id WHERE c.room_id=$1 AND c.org_id=$2 AND c.term_id=$3 AND c.meeting_id IS NULL
        AND (c.requests>=4 OR c.choices IS NOT NULL)
        ORDER BY CASE c.kind WHEN 'special' THEN 1 WHEN 'joint' THEN 2 ELSE 0 END,coalesce(c.required_at,c.choices),c.id LIMIT 20")
        .bind(room).bind(a.org()).bind(a.term()).fetch_all(&mut *a.tx).await?;
    let motions:Vec<Topic>=sqlx::query_as("SELECT id,'rule' kind,title,
        reason||E'\\n'||CASE WHEN article='adopt' THEN '규율 → 발의·이력에서 제정 원문을 확인하세요.' ELSE proposed END AS details
        FROM rule_state WHERE room_id=$1 AND org_id=$2 AND term_id=$3 AND status='ready'
          AND NOT EXISTS(SELECT FROM rule_versions WHERE org_id=$2 AND effective_at>now())
        ORDER BY (article LIKE 'bylaw-%') DESC,ready_at,id LIMIT 20")
        .bind(room).bind(a.org()).bind(a.term()).fetch_all(&mut *a.tx).await?;
    let (org, term) = (a.org(), a.term());
    if !motions.is_empty() && !approval::acting(&mut a.tx, org, term).await? {
        topics.extend(motions);
    }
    Ok(topics)
}
// Keep the five fixed topics together between reconsiderations and new business.
pub(super) async fn plan(
    a: &mut Actor,
    room: Uuid,
    regular: bool,
    body: &Value,
) -> AuthResult<(Vec<String>, Vec<String>, Vec<(i32, Uuid, bool)>)> {
    let mut agenda = vec![];
    let mut briefs = vec![];
    let mut links = vec![];
    let fixed = if regular { 5 } else { 0 };
    let mut queue = pending(a, room).await?;
    queue.truncate(20 - fixed);
    for first in [true, false] {
        for topic in queue.iter().filter(|t| t.first() == first) {
            agenda.push(topic.title.clone());
            briefs.push(topic.details.clone());
            links.push((agenda.len() as i32, topic.id, topic.kind == "rule"));
        }
        if first && regular {
            agenda.extend(regular::AGENDA.iter().map(|s| s.to_string()));
            briefs.resize(agenda.len(), String::new());
        }
    }
    let extra = strings(
        &body["agenda"],
        usize::from(agenda.is_empty()),
        20 - agenda.len(),
    )?;
    if extra.iter().any(|s| agenda.contains(s)) {
        return Err(INVALID);
    }
    agenda.extend(extra);
    Ok((agenda, briefs, links))
}
pub(super) async fn current(db: &mut PgConnection, m: &Meeting) -> AuthResult<Option<Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('kind',c.kind,
        'rule',CASE WHEN c.kind='emergency' THEN 'emergency' ELSE 'general' END,
        'options',coalesce(o.payload,'[\"찬성\",\"반대\",\"기권\"]'::jsonb),
        'voted',EXISTS(SELECT FROM votes WHERE meeting_id=l.meeting_id AND position=l.position))
        FROM council_agenda l JOIN council_cases c ON c.id=l.item LEFT JOIN council_actions o ON o.item=l.item AND o.kind='options'
        WHERE l.meeting_id=$1 AND l.position=$2 AND c.kind<>'special'
        UNION ALL SELECT jsonb_build_object('kind','rule','rule',CASE WHEN p.article LIKE 'bylaw-%' THEN 'bylaw' ELSE 'charter' END,
            'options',jsonb_build_array('찬성','반대','기권'),'voted',EXISTS(SELECT FROM votes WHERE meeting_id=l.meeting_id AND position=l.position))
        FROM rule_agenda l JOIN rule_motions p ON p.id=l.motion WHERE l.meeting_id=$1 AND l.position=$2")
        .bind(m.id).bind(m.position).fetch_optional(db).await?)
}
pub(super) async fn check(
    db: &mut PgConnection,
    m: &Meeting,
    body: Option<&Value>,
) -> AuthResult<()> {
    let Some(link) = current(db, m).await? else {
        return Ok(());
    };
    if let Some(b) = body {
        if link["voted"] == true {
            return Err(CONFLICT);
        }
        if b["options"] != link["options"]
            || b["rule"].as_str().unwrap_or("general") != link["rule"]
            || b["title"] != m.agenda[(m.position - 1) as usize]
        {
            return Err(INVALID);
        }
    } else if link["voted"] != true {
        return Err(CONFLICT);
    }
    Ok(())
}
