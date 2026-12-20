use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binder {
    semester: i16,
    volume: i32,
    location: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draw {
    count: i32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultInput {
    inspection_id: Uuid,
    matched: bool,
    #[serde(default)]
    note: String,
}

pub(super) async fn manage(a: &mut Actor, op: Action, body: Value) -> AuthResult<Value> {
    let (org, term, user) = (a.org(), a.term(), a.user());
    let leadership = matches!(a.member.role, Role::President | Role::VicePresident);
    match op {
        Action::Bind if a.member.role == Role::Treasurer => {
            let b: Binder = input(body)?;
            if b.volume <= 0 || !matches!(b.semester, 1 | 2) {
                return Err(INVALID);
            }
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO binders(org_id,term_id,semester,volume,location)
                VALUES($1,$2,$3,$4,$5) RETURNING id",
            )
            .bind(org)
            .bind(term)
            .bind(b.semester)
            .bind(b.volume)
            .bind(nonempty(&b.location, 160)?)
            .fetch_one(&mut *a.tx)
            .await
            .map_err(expenses::conflict)?;
            audit(
                a,
                "BINDER_CREATED",
                "binder",
                id,
                None,
                &json!({"volume":b.volume,"semester":b.semester}),
            )
            .await?;
            Ok(json!({"id":id}))
        }
        Action::Sample if leadership => {
            let d: Draw = input(body)?;
            if d.count < 1 {
                return Err(INVALID);
            }
            let items:Vec<Value>=sqlx::query_scalar("INSERT INTO inspection_items(org_id,term_id,receipt_id,picked_by)
                SELECT $1,$2,c.receipt_id,$3 FROM receipt_checks c WHERE c.term_id=$2 AND c.org_id=$1 AND c.binder_id IS NOT NULL
                AND NOT EXISTS (SELECT FROM inspection_items i LEFT JOIN inspection_results r ON r.id=i.id
                    WHERE i.receipt_id=c.receipt_id AND r.id IS NULL)
                ORDER BY random() LIMIT $4 RETURNING jsonb_build_object('id',id,'receipt_id',receipt_id)")
                .bind(org).bind(term).bind(user).bind(d.count).fetch_all(&mut *a.tx).await?;
            if items.len() != d.count as usize {
                return Err(INVALID);
            }
            audit(
                a,
                "INSPECTION_SELECTED",
                "term",
                term,
                None,
                &json!({"count":d.count}),
            )
            .await?;
            Ok(json!({"items":items}))
        }
        Action::Inspect if leadership => {
            let r: ResultInput = input(body)?;
            let note = if r.matched && r.note.trim().is_empty() {
                ""
            } else {
                nonempty(&r.note, 500)?
            };
            let result=sqlx::query("INSERT INTO inspection_results(id,org_id,checked_by,matched,note)
                SELECT id,org_id,$1,$2,$3 FROM inspection_items WHERE id=$4 AND org_id=$5 AND term_id=$6")
                .bind(user).bind(r.matched).bind(note).bind(r.inspection_id).bind(org).bind(term)
                .execute(&mut *a.tx).await.map_err(expenses::conflict)?;
            if result.rows_affected() != 1 {
                return Err(MISSING);
            }
            audit(
                a,
                "INSPECTION_RECORDED",
                "inspection",
                r.inspection_id,
                None,
                &json!({"matched":r.matched}),
            )
            .await?;
            Ok(json!({"id":r.inspection_id}))
        }
        _ => Err(DENIED),
    }
}
