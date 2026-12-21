use super::*;
use axum::response::{IntoResponse, Response};

pub(super) async fn issue(mut a: Actor) -> AuthResult {
    allowed(&a)?;
    let token = crypto::token()?;
    sqlx::query("INSERT INTO calendar_feeds(org_id,term_id,user_id,session_id,fingerprint)
 VALUES($1,$2,$3,$4,$5) ON CONFLICT(term_id,user_id) DO UPDATE SET session_id=excluded.session_id,fingerprint=excluded.fingerprint")
 .bind(a.org()).bind(a.term()).bind(a.user()).bind(a.session_id).bind(crypto::fingerprint(&token)).execute(&mut *a.tx).await?;
    a.tx.commit().await?;
    Ok(Json(json!({"token":token})))
}
pub(super) async fn revoke(mut a: Actor) -> AuthResult {
    allowed(&a)?;
    sqlx::query("DELETE FROM calendar_feeds WHERE org_id=$1 AND term_id=$2 AND user_id=$3")
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .execute(&mut *a.tx)
        .await?;
    a.tx.commit().await?;
    Ok(Json(json!({"removed":true})))
}
#[derive(Deserialize)]
pub(super) struct Feed {
    token: String,
}
pub(super) async fn feed(auth: Auth, Query(feed): Query<Feed>) -> AuthResult<Response> {
    if feed.token.len() != 43 {
        return Err(UNAUTHORIZED);
    }
    // A subscription cannot keep a session alive. Re-evaluate the active mandate,
    // second factor and room memberships on every refresh.
    let (org_id, user_id, id, term): (Uuid, Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT f.org_id,f.user_id,f.session_id,f.term_id FROM calendar_feeds f
 JOIN sessions s ON s.id=f.session_id AND s.user_id=f.user_id AND s.org_id=f.org_id
 JOIN users u ON u.id=f.user_id WHERE f.fingerprint=$1 AND u.disabled_at IS NULL
 AND (s.totp_verified OR u.totp_secret IS NULL) AND s.revoked_at IS NULL",
    )
    .bind(crypto::fingerprint(&feed.token))
    .fetch_optional(&auth.pool)
    .await?
    .ok_or(UNAUTHORIZED)?;
    let mut a = Actor::authorize(
        &auth.pool,
        Session {
            org_id,
            user_id,
            id,
        },
        Filters {
            term_id: Some(term.try_into().map_err(|_| INTERNAL)?),
            ..Default::default()
        },
        Target::default(),
    )
    .await?;
    Ok((
        [
            ("content-type", "text/calendar; charset=utf-8"),
            ("cache-control", "private, no-store"),
            ("referrer-policy", "no-referrer"),
        ],
        build(&mut a).await?,
    )
        .into_response())
}
pub(super) async fn download(mut a: Actor) -> AuthResult {
    Ok(Json(json!({"ics":build(&mut a).await?})))
}
fn text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}
fn line(out: &mut String, s: &str) {
    let mut width = 0;
    for ch in s.chars() {
        if width + ch.len_utf8() > 75 {
            out.push_str("\r\n ");
            width = 1
        }
        out.push(ch);
        width += ch.len_utf8();
    }
    out.push_str("\r\n");
}
fn stamp(t: i64, day: bool) -> AuthResult<String> {
    let v =
        OffsetDateTime::from_unix_timestamp(t + if day { KST } else { 0 }).map_err(|_| INVALID)?;
    let date = format!("{:04}{:02}{:02}", v.year(), v.month() as u8, v.day());
    Ok(if day {
        date
    } else {
        format!("{date}T{:02}{:02}{:02}Z", v.hour(), v.minute(), v.second())
    })
}
fn entry(out: &mut String, id: &str, d: &Details, updated: i64, rev: i32) -> AuthResult<()> {
    line(out, "BEGIN:VEVENT");
    line(out, &format!("UID:{id}@student-council"));
    line(out, &format!("DTSTAMP:{}", stamp(updated, false)?));
    line(out, &format!("SEQUENCE:{rev}"));
    line(out, &format!("SUMMARY:{}", text(&d.title)));
    line(
        out,
        if rev == 0 {
            "CATEGORIES:마감"
        } else if d.meeting {
            "CATEGORIES:회의"
        } else {
            "CATEGORIES:행사"
        },
    );
    for (key, t) in [("DTSTART", d.start), ("DTEND", d.end)] {
        let suffix = if d.all_day { ";VALUE=DATE" } else { "" };
        line(out, &format!("{key}{suffix}:{}", stamp(t, d.all_day)?));
    }
    for (key, v) in [("LOCATION", &d.location), ("DESCRIPTION", &d.description)] {
        if !v.is_empty() {
            line(out, &format!("{key}:{}", text(v)))
        }
    }
    match d.repeat.as_str() {
        "weekly" => line(out, "RRULE:FREQ=WEEKLY"),
        "biweekly" => line(out, "RRULE:FREQ=WEEKLY;INTERVAL=2"),
        "monthly" => line(out, "RRULE:FREQ=MONTHLY"),
        _ => (),
    }
    if let Some(n) = d.reminder {
        line(out, "BEGIN:VALARM");
        line(out, "ACTION:DISPLAY");
        line(out, &format!("TRIGGER:-PT{n}M"));
        line(out, &format!("DESCRIPTION:{}", text(&d.title)));
        line(out, "END:VALARM");
    }
    line(out, "END:VEVENT");
    Ok(())
}
async fn build(a: &mut Actor) -> AuthResult<String> {
    let mut out = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Student Council//Calendar 1.0//KO\r\nCALSCALE:GREGORIAN\r\n",
    );
    for mut e in events(a).await? {
        if e.created_by != a.user() && !e.details.attendees.contains(&a.user()) {
            e.details.reminder = None
        }
        entry(
            &mut out,
            &e.id.to_string(),
            &e.details,
            e.changed,
            e.revision,
        )?;
    }
    let now = OffsetDateTime::now_utc().unix_timestamp();
    for row in deadlines(a).await? {
        let start = row["start"].as_i64().ok_or(INTERNAL)?;
        let all_day = row["all_day"] == true;
        let d = Details {
            title: format!(
                "{} · {}",
                row["label"].as_str().ok_or(INTERNAL)?,
                row["title"].as_str().ok_or(INTERNAL)?
            ),
            start,
            meeting: false,
            end: start + if all_day { DAY } else { 60 },
            all_day,
            repeat: "none".into(),
            reminder: None,
            attendees: vec![],
            record_id: None,
            location: String::new(),
            description: String::new(),
        };
        entry(&mut out, row["id"].as_str().ok_or(INTERNAL)?, &d, now, 0)?;
    }
    line(&mut out, "END:VCALENDAR");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folds_utf8_and_prevents_property_injection() {
        let mut out = String::new();
        let title = text(&("음악회, 장소;".repeat(20) + "\r\nEND:VEVENT"));
        line(&mut out, &format!("SUMMARY:{title}"));
        assert!(out.split("\r\n").all(|s| s.len() <= 75));
        assert!(out.replace("\r\n ", "").contains(r"\nEND:VEVENT"));
        assert!(!out.contains("\r\nEND:VEVENT"));
    }
    #[test]
    fn dates_follow_korean_midnight_and_times_use_utc() -> AuthResult<()> {
        assert_eq!(stamp(15 * 3600, true)?, "19700102");
        assert_eq!(stamp(15 * 3600, false)?, "19700101T150000Z");
        Ok(())
    }
}
