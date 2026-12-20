//! A small indexed watermark check also sees changes committed by other server
//! instances. Never pin an actor transaction or extend idle sessions on a tick.
use super::*;
use axum::{
    extract::{
        WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
};
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::{self, Instant};

struct Subscription {
    pool: PgPool,
    session: Uuid,
    term: Uuid,
    role: String,
    department: Option<Uuid>,
    rooms: Vec<Uuid>,
}

impl Subscription {
    async fn current(&self) -> AuthResult<(Option<Uuid>, bool, Vec<i64>)> {
        sqlx::query_as(
            "SELECT last.changed_id, (last.read_at IS NULL AND last.resolved_at IS NULL),
                ARRAY(SELECT coalesce(c.revision,0) FROM rooms r LEFT JOIN chat_changes c ON c.room_id=r.id
                    WHERE r.id=ANY($5) AND r.term_id=m.term_id AND r.org_id=m.org_id
                      AND (r.kind<>'project' OR m.role IN ('PRESIDENT','VICE_PRESIDENT','AUDITOR')
                           OR EXISTS(SELECT FROM room_members rm WHERE rm.room_id=r.id AND rm.membership_id=m.id
                            AND rm.joined_at<=now() AND (rm.left_at IS NULL OR rm.left_at>now())))
                    ORDER BY r.id)
             FROM sessions s JOIN current_memberships m ON (m.org_id,m.user_id)=(s.org_id,s.user_id)
             JOIN users u ON (u.org_id,u.id)=(s.org_id,s.user_id)
             LEFT JOIN LATERAL (SELECT n.changed_id,n.read_at,n.resolved_at FROM notifications n
                WHERE (n.org_id,n.term_id,n.recipient)=(m.org_id,m.term_id,m.user_id)
                ORDER BY n.changed_id DESC LIMIT 1) last ON true
             WHERE s.id=$1 AND m.term_id=$2 AND m.role=$3 AND m.department_id IS NOT DISTINCT FROM $4
               AND s.revoked_at IS NULL AND s.last_used_at>clock_timestamp()-make_interval(days=>council_setting(s.org_id,'session_days'))
               AND (s.totp_verified OR (u.totp_secret IS NULL AND NOT EXISTS (
                 SELECT FROM accessible_memberships a WHERE a.org_id=s.org_id AND a.user_id=s.user_id
                   AND a.role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER'))))")
            .bind(self.session).bind(self.term).bind(&self.role).bind(self.department).bind(&self.rooms)
            .fetch_optional(&self.pool).await?.ok_or(DENIED)
    }

    async fn run(self, mut socket: WebSocket) {
        let mut previous = None;
        let mut chat = None;
        let mut tick = time::interval(Duration::from_millis(300));
        tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let mut pong = Instant::now();
        let mut ping = pong;
        loop {
            tokio::select! {
                message = socket.recv() => match message {
                    Some(Ok(Message::Pong(_))) => pong=Instant::now(),
                    Some(Ok(Message::Ping(_))) => (),
                    _ => break,
                },
                _ = tick.tick() => {
                    if pong.elapsed() > Duration::from_secs(45) { break; }
                    let Ok((watermark, created, revisions)) = self.current().await else { break; };
                    if previous != Some(watermark) {
                        let event = match (previous, created) {
                            (None, _) => "notification.sync",
                            (_, true) => "notification.created",
                            (_, false) => "notification.updated",
                        };
                        previous = Some(watermark);
                        let message = Message::Text(json!({"event":event}).to_string().into());
                        if !send(&mut socket, message).await { break; }
                    }
                    if chat.replace(revisions.clone()).is_some_and(|old|old!=revisions)
                        && !send(&mut socket,Message::Text(r#"{"event":"chat.updated"}"#.into())).await {break;}
                    if ping.elapsed() >= Duration::from_secs(15) {
                        ping = Instant::now();
                        if !send(&mut socket, Message::Ping(Default::default())).await { break; }
                    }
                }
            }
        }
        let _ = time::timeout(Duration::from_secs(1), socket.send(Message::Close(None))).await;
    }
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        time::timeout(Duration::from_secs(5), socket.send(message)).await,
        Ok(Ok(()))
    )
}

pub(super) async fn open(auth: Auth, actor: Actor, ws: WebSocketUpgrade) -> AuthResult<Response> {
    if actor.member.role != Role::Auditor || actor.member.archived {
        notifications::allowed(&actor)?;
    }
    let sub = Subscription {
        pool: auth.pool,
        rooms: actor.rooms(),
        session: actor.session_id,
        term: actor.term(),
        role: json!(actor.member.role)
            .as_str()
            .ok_or(INTERNAL)?
            .to_owned(),
        department: actor.member.department_id.map(Uuid::from),
    };
    actor.tx.commit().await?;
    Ok(ws
        .max_message_size(1024)
        .max_frame_size(1024)
        .on_upgrade(move |socket| sub.run(socket)))
}
