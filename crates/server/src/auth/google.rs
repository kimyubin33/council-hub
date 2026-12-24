//! Desktop OAuth. The server exchanges codes with Google, verifies the ID
//! token and discards provider credentials. Nothing here creates a membership.
use super::{
    Auth, AuthResult, CONFLICT, DENIED, FAILED, INVALID, Input, UNAVAILABLE, audit, crypto, login,
    nonempty, sessions::Session,
};
use axum::{Extension, Json};
use core_types::OrgId;
use data_encoding::BASE64URL_NOPAD;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use uuid::Uuid;

#[cfg(test)]
mod tests;

const LIFETIME: Duration = Duration::from_secs(180);
const KEYS: &str = "https://www.googleapis.com/oauth2/v3/certs";
const EXCHANGE: &str = "https://oauth2.googleapis.com/token";

struct Attempt {
    org: Uuid,
    session: Option<Uuid>,
    nonce: String,
    challenge: String,
    redirect: String,
    device: String,
    created: Instant,
}
struct Provider {
    client_id: String,
    secret: Option<String>,
    http: reqwest::Client,
    pending: Mutex<HashMap<Vec<u8>, Attempt>>,
    keys: Mutex<Option<(Instant, JwkSet)>>,
    // Production always uses Google's endpoints. Only unit tests replace them.
    #[cfg(test)]
    endpoints: Option<(String, String)>,
}
#[derive(Clone)]
pub struct Google(Arc<Provider>);

impl Google {
    pub fn from_env() -> Result<Option<Self>, &'static str> {
        let read = |key| match std::env::var(key) {
            Ok(v) if !v.trim().is_empty() => Ok(Some(v.trim().to_owned())),
            Err(std::env::VarError::NotPresent) => Ok(None),
            _ => Err("Google OAuth 환경 변수의 값을 확인하세요."),
        };
        let secret = read("COUNCIL_GOOGLE_DESKTOP_CLIENT_SECRET")?;
        match read("COUNCIL_GOOGLE_DESKTOP_CLIENT_ID")? {
            Some(id) => Self::new(id, secret).map(Some),
            None if secret.is_none() => Ok(None),
            None => Err("COUNCIL_GOOGLE_DESKTOP_CLIENT_ID가 필요합니다."),
        }
    }
    fn new(client_id: String, secret: Option<String>) -> Result<Self, &'static str> {
        if !client_id
            .strip_suffix(".apps.googleusercontent.com")
            .is_some_and(|id| {
                !id.is_empty()
                    && id.len() <= 200
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err("Google 데스크톱 클라이언트 ID를 확인하세요.");
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| "Google 인증 연결을 준비할 수 없습니다.")?;
        Ok(Self(Arc::new(Provider {
            client_id,
            secret,
            http,
            pending: Mutex::default(),
            keys: Mutex::default(),
            #[cfg(test)]
            endpoints: None,
        })))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
    org_id: OrgId,
    device_name: String,
    port: u16,
    code_challenge: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Verify {
    attempt: String,
    code: String,
    code_verifier: String,
}
#[derive(Deserialize)]
struct Identity {
    hd: Option<String>,
    sub: String,
    email: String,
    email_verified: bool,
    nonce: String,
    azp: Option<String>,
    aud: String,
}

pub(super) async fn availability(_: Auth, provider: Option<Extension<Google>>) -> AuthResult {
    Ok(Json(json!({"enabled":provider.is_some()})))
}

pub(super) async fn start(
    auth: Auth,
    provider: Option<Extension<Google>>,
    Input(input): Input<Start>,
) -> AuthResult {
    begin(auth, provider, input, None).await
}
pub(super) async fn link_start(
    auth: Auth,
    session: Session,
    provider: Option<Extension<Google>>,
    Input(input): Input<Start>,
) -> AuthResult {
    begin(auth, provider, input, Some(session)).await
}
async fn begin(
    auth: Auth,
    provider: Option<Extension<Google>>,
    input: Start,
    session: Option<Session>,
) -> AuthResult {
    let Extension(google) = provider.ok_or(UNAVAILABLE)?;
    let org = Uuid::from(input.org_id);
    if input.port < 1024
        || !BASE64URL_NOPAD
            .decode(input.code_challenge.as_bytes())
            .is_ok_and(|v| v.len() == 32)
    {
        return Err(INVALID);
    }
    let device = nonempty(&input.device_name, 80)?.to_owned();
    if let Some(ref s) = session
        && s.org_id != org
    {
        return Err(DENIED);
    }
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM orgs WHERE id=$1)")
        .bind(org)
        .fetch_one(&auth.pool)
        .await?
    {
        return Err(FAILED);
    }
    let mut pending = google.0.pending.lock().await;
    pending.retain(|_, a| a.created.elapsed() < LIFETIME);
    if pending.len() >= 1024 {
        return Err(UNAVAILABLE);
    }
    let id = crypto::token()?;
    let nonce = crypto::token()?;
    pending.insert(
        crypto::fingerprint(&id),
        Attempt {
            org,
            session: session.map(|s| s.id),
            nonce: nonce.clone(),
            challenge: input.code_challenge,
            redirect: format!("http://127.0.0.1:{}/", input.port),
            device,
            created: Instant::now(),
        },
    );
    Ok(Json(
        json!({"attempt":id,"client_id":google.0.client_id,"nonce":nonce,"expires_in":LIFETIME.as_secs()}),
    ))
}

pub(super) async fn verify(
    auth: Auth,
    provider: Option<Extension<Google>>,
    Input(input): Input<Verify>,
) -> AuthResult {
    let Extension(google) = provider.ok_or(UNAVAILABLE)?;
    let (attempt, identity) = google.0.complete(input, None).await?;
    let hosted = identity.email.to_ascii_lowercase().ends_with("@gmail.com")
        || identity.hd.as_deref().is_some_and(|v| !v.is_empty());
    if let Some(next) = super::officers::begin(
        &auth,
        attempt.org,
        &identity.sub,
        &identity.email,
        hosted,
        &attempt.device,
    )
    .await?
    {
        return Ok(next);
    }
    if let Some(next) = super::workspace::join::begin(
        &auth,
        attempt.org,
        &identity.sub,
        &identity.email,
        &attempt.device,
    )
    .await?
    {
        return Ok(next);
    }
    login::google(&auth, attempt.org, &identity.sub, &attempt.device).await
}

pub(super) async fn link_verify(
    auth: Auth,
    session: Session,
    provider: Option<Extension<Google>>,
    Input(input): Input<Verify>,
) -> AuthResult {
    let Extension(google) = provider.ok_or(UNAVAILABLE)?;
    let (_, identity) = google.0.complete(input, Some(session.id)).await?;
    // Explicit linking only, from a fresh session with proof of the existing
    // account. The member login flow has already checked any required TOTP.
    let mut tx = auth.pool.begin().await?;
    let ok=sqlx::query_scalar::<_,Uuid>(
        "SELECT u.id FROM users u JOIN sessions s ON (s.org_id,s.user_id)=(u.org_id,u.id)
         WHERE s.id=$1 AND s.org_id=$2 AND s.user_id=$3 AND s.revoked_at IS NULL
         AND s.created_at > clock_timestamp()-interval '5 minutes'
         AND u.disabled_at IS NULL AND lower(u.email)=lower($4)
         AND (u.locked_until IS NULL OR u.locked_until<=clock_timestamp())
         AND (u.totp_secret IS NULL OR s.totp_verified)
         AND EXISTS (SELECT FROM current_memberships m WHERE m.org_id=u.org_id AND m.user_id=u.id
           AND (m.role='DEPT_LEAD' OR (m.role='TREASURER' AND s.totp_verified)))
         AND NOT EXISTS (SELECT FROM current_memberships m WHERE m.org_id=u.org_id AND m.user_id=u.id
           AND m.role NOT IN ('DEPT_LEAD','TREASURER'))
         FOR UPDATE OF u,s")
        .bind(session.id).bind(session.org_id).bind(session.user_id).bind(&identity.email)
        .fetch_optional(&mut *tx).await?;
    if ok.is_none() {
        return Err(DENIED);
    }
    let linked=sqlx::query("INSERT INTO google_identities(org_id,user_id,subject) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
        .bind(session.org_id).bind(session.user_id).bind(&identity.sub).execute(&mut *tx).await?;
    if linked.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    audit(
        &mut tx,
        session.org_id,
        Some(session.user_id),
        "GOOGLE_LINKED",
        "user",
        session.user_id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"linked":true})))
}

impl Provider {
    async fn complete(
        &self,
        input: Verify,
        session: Option<Uuid>,
    ) -> AuthResult<(Attempt, Identity)> {
        let a = self
            .pending
            .lock()
            .await
            .remove(&crypto::fingerprint(&input.attempt))
            .ok_or(FAILED)?;
        if a.created.elapsed() >= LIFETIME
            || a.session != session
            || input.code_verifier.len() != 43
            || BASE64URL_NOPAD.encode(&crypto::fingerprint(&input.code_verifier)) != a.challenge
        {
            return Err(FAILED);
        }
        let code = nonempty(&input.code, 2048)?;
        let mut params = vec![
            ("grant_type", "authorization_code"),
            ("client_id", self.client_id.as_str()),
            ("code", code),
            ("redirect_uri", a.redirect.as_str()),
            ("code_verifier", input.code_verifier.as_str()),
        ];
        if let Some(secret) = &self.secret {
            params.push(("client_secret", secret.as_str()))
        }
        let (exchange, keys) = (EXCHANGE, KEYS);
        #[cfg(test)]
        let (exchange, keys) = self
            .endpoints
            .as_ref()
            .map(|(e, k)| (e.as_str(), k.as_str()))
            .unwrap_or((exchange, keys));
        let response = self
            .http
            .post(exchange)
            .form(&params)
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        if response.status().is_client_error() {
            return Err(FAILED);
        }
        #[derive(Deserialize)]
        struct Tokens {
            id_token: String,
        }
        let token = read_json::<Tokens>(response).await?.id_token;
        let head = decode_header(&token).map_err(|_| FAILED)?;
        let kid = head.kid.ok_or(FAILED)?;
        if head.alg != Algorithm::RS256 || kid.is_empty() {
            return Err(FAILED);
        }
        let key = self.signing_key(keys, &kid).await?;
        let identity = self.validate(&token, &key, &a.nonce)?;
        if a.created.elapsed() >= LIFETIME {
            return Err(FAILED);
        }
        Ok((a, identity))
    }
    async fn signing_key(&self, url: &str, kid: &str) -> AuthResult<DecodingKey> {
        let mut cache = self.keys.lock().await;
        if cache
            .as_ref()
            .is_none_or(|(until, _)| *until <= Instant::now())
        {
            let response = self.http.get(url).send().await.map_err(|_| UNAVAILABLE)?;
            let ttl = response
                .headers()
                .get("cache-control")
                .and_then(|h| h.to_str().ok())
                .and_then(|h| {
                    h.split(',')
                        .find_map(|p| p.trim().strip_prefix("max-age=")?.parse::<u64>().ok())
                })
                .unwrap_or(60)
                .min(3600);
            *cache = Some((
                Instant::now() + Duration::from_secs(ttl),
                read_json(response).await?,
            ));
        }
        let jwk = cache
            .as_ref()
            .and_then(|(_, ks)| ks.find(kid))
            .ok_or(FAILED)?;
        DecodingKey::from_jwk(jwk).map_err(|_| FAILED)
    }
    fn validate(&self, token: &str, key: &DecodingKey, nonce: &str) -> AuthResult<Identity> {
        let mut rules = Validation::new(Algorithm::RS256);
        rules.set_issuer(&["https://accounts.google.com", "accounts.google.com"]);
        rules.set_audience(&[&self.client_id]);
        rules.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
        rules.leeway = 0;
        rules.validate_nbf = true;
        let identity = decode::<Identity>(token, key, &rules)
            .map_err(|_| FAILED)?
            .claims;
        if !identity.email_verified
            || identity.nonce != nonce
            || identity.aud != self.client_id
            || identity.azp.as_ref().is_some_and(|v| v != &self.client_id)
            || identity.sub.is_empty()
            || identity.sub.len() > 255
            || identity.sub.chars().any(char::is_whitespace)
            || identity.email.is_empty()
            || identity.email.len() > 254
            || !identity.email.contains('@')
        {
            return Err(FAILED);
        }
        Ok(identity)
    }
}

async fn read_json<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
) -> AuthResult<T> {
    if !response.status().is_success() {
        return Err(UNAVAILABLE);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
        if bytes.len() + chunk.len() > 128 * 1024 {
            return Err(UNAVAILABLE);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)
}
