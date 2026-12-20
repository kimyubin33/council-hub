use super::*;
use data_encoding::BASE64;

async fn items(a: &mut Actor, expense: Option<Uuid>) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar("SELECT (to_jsonb(r)-'org_id'-'term_id'-'spender') ||
        jsonb_build_object('mine',r.spender=$3,'title',v.title,'department',d.name,'line',p.name,
        'alternate',CASE WHEN $4::uuid IS NULL THEN (SELECT u.name FROM current_memberships c JOIN users u ON u.id=c.user_id
             WHERE c.term_id=r.term_id AND c.role='TREASURER' AND c.user_id NOT IN ($3,r.spender) ORDER BY u.id LIMIT 1) END,
        'amount',r.amount::text,'approved',x.amount::text,'settlement',s.status,'actual',s.actual::text,
        'variance',s.reason,'entry_id',s.entry_id,'supplement',s.document_id,
        'ready',coalesce(s.status='Submitted' AND NOT EXISTS(SELECT FROM receipt_state other
            WHERE other.id=ANY(s.receipt_ids) AND other.status NOT IN ('Confirmed','Lost')),false))
        FROM receipt_state r JOIN expense_requests x ON x.id=r.expense_id
        JOIN document_versions v ON v.id=x.version_id JOIN departments d ON d.id=x.department_id
        JOIN budget_lines p ON p.id=x.line_id LEFT JOIN settlement_state s ON s.expense_id=r.expense_id
        WHERE r.org_id=$1 AND r.term_id=$2 AND (CASE WHEN $4::uuid IS NULL THEN r.status<>'Excluded' ELSE r.expense_id=$4 END) ORDER BY r.captured_on DESC,r.serial DESC")
        .bind(a.org()).bind(a.term()).bind(a.user()).bind(expense).fetch_all(&mut *a.tx).await?)
}

pub(in super::super) async fn expense(mut a: Actor) -> AuthResult {
    let term = a.term();
    Timeline::lock(&mut a.tx, term).await?;
    let x = load(&mut a).await?;
    let mut data:Value=sqlx::query_scalar("SELECT jsonb_build_object('id',x.id,'title',v.title,'department',d.name,
        'line',l.name,'semester',l.semester,'purpose',x.purpose,'payment',x.payment,'planned_on',x.planned_on,
        'approved',x.amount::text,'actual',s.actual::text,'reason',s.reason,'rejection',s.rejection,
        'status',s.status,'entry_id',s.entry_id,'supplement',s.document_id)
        FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
        JOIN budget_lines l ON l.id=x.line_id JOIN departments d ON d.id=x.department_id
        LEFT JOIN settlement_state s ON s.expense_id=x.id WHERE x.id=$1")
        .bind(x.id).fetch_one(&mut *a.tx).await?;
    data["can_submit"] = json!(!a.member.archived && x.owner(&a).is_ok());
    data["receipts"] = json!(items(&mut a, Some(x.id)).await?);
    a.tx.commit().await?;
    Ok(Json(data))
}
pub(in super::super) async fn queue(mut a: Actor) -> AuthResult {
    if !staff(&a.member) {
        return Err(DENIED);
    }
    let (org, term, user) = (a.org(), a.term(), a.user());
    Timeline::lock(&mut a.tx, term).await?;
    let receipts = items(&mut a, None).await?;
    let binders: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'semester',semester,'volume',volume,'location',location)
        FROM binders WHERE org_id=$1 AND term_id=$2 ORDER BY semester,volume",
    )
    .bind(org)
    .bind(term)
    .fetch_all(&mut *a.tx)
    .await?;
    let inspections: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',i.id,'receipt_id',i.receipt_id,
        'matched',r.matched,'note',r.note,'date',(i.created_at AT TIME ZONE 'Asia/Seoul')::date)
        FROM inspection_items i LEFT JOIN inspection_results r ON r.id=i.id
        WHERE i.org_id=$1 AND i.term_id=$2 ORDER BY i.id DESC",
    )
    .bind(org)
    .bind(term)
    .fetch_all(&mut *a.tx)
    .await?;
    let rotate: bool = sqlx::query_scalar(
        "SELECT count(*)=2 FROM (SELECT reviewer FROM receipt_checks
        WHERE term_id=$1 ORDER BY created_at DESC,receipt_id DESC LIMIT 2) c WHERE reviewer=$2",
    )
    .bind(term)
    .bind(user)
    .fetch_one(&mut *a.tx)
    .await?;
    a.tx.commit().await?;
    Ok(Json(
        json!({"receipts":receipts,"binders":binders,"inspections":inspections,"rotate":rotate,
        "can_check":!a.member.archived && a.member.role==Role::Treasurer,
        "can_inspect":!a.member.archived && matches!(a.member.role,Role::President|Role::VicePresident)}),
    ))
}
pub(in super::super) async fn original(mut a: Actor) -> AuthResult {
    let x = load(&mut a).await?;
    let id = Uuid::from(a.target.receipt_id.ok_or(INVALID)?);
    let (name, bytes): (String, Vec<u8>) = sqlx::query_as(
        "SELECT filename,original FROM receipts
        WHERE id=$1 AND expense_id=$2 AND sha256(original)=digest",
    )
    .bind(id)
    .bind(x.id)
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(CONFLICT)?;
    a.tx.commit().await?;
    Ok(Json(json!({"name":name,"data":BASE64.encode(&bytes)})))
}
