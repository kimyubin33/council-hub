use super::*;
use core_approval::{Delegation, DelegationEventKind, Matter};
use core_types::UserId;

pub(super) struct Timeline {
    org: Uuid,
    term: Uuid,
    previous: Vec<Delegation>,
    pub members: Vec<Member>,
    pub book: Delegations,
    pub closes_at: u64,
    pub refresh_notifications: bool,
}

impl Timeline {
    pub(super) async fn lock(db: &mut PgConnection, term: Uuid) -> AuthResult<()> {
        // Use a separate statement so subsequent reads see the preceding commit.
        // No application-level mutex or session-local state.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,24))")
            .bind(term.to_string())
            .execute(&mut *db)
            .await?;
        Ok(())
    }

    pub async fn load(db: &mut PgConnection, org: Uuid, term: Uuid) -> AuthResult<Self> {
        Self::lock(db, term).await?;
        Self::load_locked(db, org, term).await
    }

    // The command path takes the same lock before checking for a saved receipt.
    pub(super) async fn load_locked(
        db: &mut PgConnection,
        org: Uuid,
        term: Uuid,
    ) -> AuthResult<Self> {
        let (now, close): (i64, i64) = sqlx::query_as(
            "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint,
             extract(epoch FROM ((ends_on+1)::timestamp AT TIME ZONE 'Asia/Seoul'))::bigint
             FROM terms WHERE org_id=$1 AND id=$2",
        )
        .bind(org)
        .bind(term)
        .fetch_one(&mut *db)
        .await?;
        let members: Vec<Member> = sqlx::query_scalar::<_, Value>(
            "SELECT jsonb_build_object('org_id',m.org_id,'term_id',m.term_id,'user_id',m.user_id,
               'department_id',m.department_id,'role',m.role,'archived',false)
             FROM memberships m JOIN current_memberships c ON c.id=m.id
             WHERE m.org_id=$1 AND m.term_id=$2 ORDER BY m.user_id FOR SHARE OF m",
        )
        .bind(org)
        .bind(term)
        .fetch_all(&mut *db)
        .await?
        .into_iter()
        .map(stored)
        .collect::<AuthResult<_>>()?;
        let previous: Vec<Delegation> = sqlx::query_scalar::<_, Value>(
            "SELECT entry FROM delegations WHERE org_id=$1 AND term_id=$2 ORDER BY id",
        )
        .bind(org)
        .bind(term)
        .fetch_all(&mut *db)
        .await?
        .into_iter()
        .map(stored)
        .collect::<AuthResult<_>>()?;
        let (at, roster) =
            if previous.is_empty() {
                (now, members.clone())
            } else {
                let (at,prior):(i64,Value)=sqlx::query_as(
                "SELECT observed_at,members FROM delegation_rosters WHERE org_id=$1 AND term_id=$2")
                .bind(org).bind(term).fetch_one(&mut *db).await?;
                (at, stored(prior)?)
            };
        let mut book = Delegations::restore(
            org.try_into().map_err(|_| INTERNAL)?,
            term.try_into().map_err(|_| INTERNAL)?,
            at as u64,
            &roster,
            previous.clone(),
        )?;
        book.advance_to(now as u64)?;
        book.replace_roster(&members)?;
        Ok(Self {
            org,
            term,
            previous,
            members,
            book,
            closes_at: close as u64,
            refresh_notifications: false,
        })
    }

    pub fn member(&self, id: UserId) -> AuthResult<Member> {
        self.members
            .iter()
            .find(|m| m.user_id == id)
            .copied()
            .ok_or(DENIED)
    }

    // Calendar transitions are effective even if the next request is a read.
    // Never change historical terms, and never attribute the clock to a reader.
    pub async fn finish_read(self, mut actor: Actor) -> AuthResult<()> {
        if !actor.member.archived {
            self.save(&mut actor.tx, None).await?;
            actor.tx.commit().await?;
        }
        Ok(())
    }

    pub async fn save(mut self, db: &mut PgConnection, actor: Option<Uuid>) -> AuthResult<()> {
        let events = self.book.drain_events();
        let mut changed = false;
        for entry in self.book.entries() {
            let old = self.previous.iter().find(|p| p.id == entry.id);
            if old == Some(entry) {
                continue;
            }
            changed = true;
            sqlx::query(
                "INSERT INTO delegations(org_id,term_id,entry) VALUES($1,$2,$3)
                ON CONFLICT (org_id,term_id,id) DO UPDATE SET entry=excluded.entry",
            )
            .bind(self.org)
            .bind(self.term)
            .bind(json!(entry))
            .execute(&mut *db)
            .await?;
            let action = match old {
                None => "DELEGATION_PROPOSED",
                Some(p) if p.consents != entry.consents => "DELEGATION_CONSENT",
                Some(_) => "DELEGATION_CHANGED",
            };
            sqlx::query("INSERT INTO audit_log(org_id,term_id,created_by,action,target_type,target_id,before_state,after_state)
                VALUES($1,$2,$3,$4,'delegation',$5,$6,$7)")
                .bind(self.org).bind(self.term).bind(actor).bind(action).bind(Uuid::from(entry.id))
                .bind(old.map(|d|json!(d))).bind(json!(entry)).execute(&mut *db).await?;
        }
        if changed {
            sqlx::query("INSERT INTO delegation_rosters(org_id,term_id,observed_at,members) VALUES($1,$2,$3,$4)
                ON CONFLICT(org_id,term_id) DO UPDATE SET observed_at=excluded.observed_at,members=excluded.members")
                .bind(self.org).bind(self.term).bind(self.book.now() as i64).bind(json!(self.members))
                .execute(&mut *db).await?;
        }
        if self.refresh_notifications || changed {
            notifications::reconcile(db, self.org, self.term, &self).await?;
        }
        for event in events {
            let (action, reason) = match event.kind {
                DelegationEventKind::Started => ("DELEGATION_STARTED", None),
                DelegationEventKind::Ended(reason) => ("DELEGATION_ENDED", Some(reason)),
            };
            sqlx::query(
                "INSERT INTO audit_log(org_id,term_id,action,target_type,target_id,after_state)
                VALUES($1,$2,$3,'delegation',$4,$5)",
            )
            .bind(self.org)
            .bind(self.term)
            .bind(action)
            .bind(Uuid::from(event.id))
            .bind(json!({"effective_at":event.at,"reason":reason}))
            .execute(&mut *db)
            .await?;
        }
        Ok(())
    }
}

pub(in crate::auth) async fn allow_grant(
    db: &mut PgConnection,
    org: Uuid,
    term: Uuid,
) -> AuthResult<()> {
    let state = Timeline::load(db, org, term).await?;
    state.book.require_allowed(Matter::RoleChange)?;
    state.save(db, None).await
}

pub(in crate::auth) async fn on_login(
    db: &mut PgConnection,
    org: Uuid,
    user: Uuid,
) -> AuthResult<()> {
    // Lock every current office in deterministic order, even if an appointment
    // has not committed yet. A password challenge alone never reaches here.
    let terms: Vec<Uuid> = sqlx::query_scalar(
        "SELECT term_id FROM current_memberships
        WHERE org_id=$1 AND user_id=$2 AND role IN ('PRESIDENT','VICE_PRESIDENT') ORDER BY term_id",
    )
    .bind(org)
    .bind(user)
    .fetch_all(&mut *db)
    .await?;
    for term in terms {
        let mut state = Timeline::load(db, org, term).await?;
        let officer = state.member(user.try_into().map_err(|_| INTERNAL)?)?;
        state.book.on_login(&officer)?;
        state.save(db, Some(user)).await?;
    }
    Ok(())
}
