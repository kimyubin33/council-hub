use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use tokio::sync::Semaphore;
use totp_rs::{Algorithm, TOTP};
use uuid::Uuid;

use super::{AuthResult, INTERNAL, UNAVAILABLE};

// Bound memory use even if an HTTP client disconnects while Argon2 is running.
static HASH_SLOTS: Semaphore = Semaphore::const_new(4);

fn random<const N: usize>() -> AuthResult<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| INTERNAL)?;
    Ok(bytes)
}

pub(super) fn token() -> AuthResult<String> {
    Ok(BASE64URL_NOPAD.encode(&random::<32>()?))
}

pub(super) fn officer_code() -> AuthResult<String> {
    Ok(data_encoding::BASE32_NOPAD.encode(&random::<10>()?))
}

pub(super) fn fingerprint(value: &str) -> Vec<u8> {
    digest(&SHA256, value.as_bytes()).as_ref().to_vec()
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> AuthResult<T> + Send + 'static,
) -> AuthResult<T> {
    let permit = tokio::time::timeout(Duration::from_secs(5), HASH_SLOTS.acquire())
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
    .map_err(|_| INTERNAL)?
}

fn encode_password(password: &str) -> AuthResult<String> {
    let salt = SaltString::encode_b64(&random::<16>()?).map_err(|_| INTERNAL)?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| INTERNAL)
}

pub(super) async fn hash_password(password: String) -> AuthResult<String> {
    blocking(move || encode_password(&password)).await
}

pub(super) async fn matches_password(password: String, stored: Option<String>) -> AuthResult<bool> {
    blocking(move || {
        let Some(encoded) = stored else {
            // Do comparable work for unknown and temporarily locked accounts.
            encode_password(&password)?;
            return Ok(false);
        };
        let hash = PasswordHash::new(&encoded).map_err(|_| INTERNAL)?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok())
    })
    .await
}

/// A server-only encryption key. No Debug or serialization of key material.
pub struct TotpKey(LessSafeKey);

impl TotpKey {
    pub fn from_hex(value: &str) -> Result<Self, &'static str> {
        let invalid =
            "COUNCIL_TOTP_KEY에는 32바이트 무작위 키를 64자리 소문자 16진수로 지정하세요.";
        let bytes = HEXLOWER.decode(value.as_bytes()).map_err(|_| invalid)?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| invalid)?;
        Ok(Self(LessSafeKey::new(key)))
    }

    pub(super) fn enroll(&self, user: Uuid, email: &str) -> AuthResult<(Vec<u8>, String)> {
        let secret = random::<20>()?;
        let uri = authenticator(secret.to_vec(), email)?.get_url();
        let nonce = random::<12>()?;
        let mut encrypted = secret.to_vec();
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(user.as_bytes()),
                &mut encrypted,
            )
            .map_err(|_| INTERNAL)?;
        let mut result = nonce.to_vec();
        result.extend(encrypted);
        Ok((result, uri))
    }

    pub(super) fn verify(
        &self,
        user: Uuid,
        encrypted: &[u8],
        code: &str,
        last_step: Option<i64>,
    ) -> AuthResult<Option<i64>> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| INTERNAL)?
            .as_secs();
        self.verify_at(user, encrypted, code, last_step, now)
    }

    fn verify_at(
        &self,
        user: Uuid,
        encrypted: &[u8],
        code: &str,
        last_step: Option<i64>,
        now: u64,
    ) -> AuthResult<Option<i64>> {
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(None);
        }
        let (nonce, body) = encrypted.split_at_checked(12).ok_or(INTERNAL)?;
        let mut body = body.to_vec();
        let secret = self
            .0
            .open_in_place(
                Nonce::try_assume_unique_for_key(nonce).map_err(|_| INTERNAL)?,
                Aad::from(user.as_bytes()),
                &mut body,
            )
            .map_err(|_| INTERNAL)?;
        let totp = authenticator(secret.to_vec(), "account")?;
        let current = now / 30;
        for step in [current, current.saturating_sub(1), current + 1] {
            if totp.check(code, step * 30) && last_step.is_none_or(|last| step as i64 > last) {
                return Ok(Some(step as i64));
            }
        }
        Ok(None)
    }
}

fn authenticator(secret: Vec<u8>, label: &str) -> AuthResult<TOTP> {
    // We check neighboring steps explicitly so we can persist the step actually used.
    TOTP::new(
        Algorithm::SHA1,
        6,
        0,
        30,
        secret,
        Some("Council Hub".into()),
        label.into(),
    )
    .map_err(|_| INTERNAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrollment_is_account_bound_and_time_steps_are_single_use()
    -> Result<(), Box<dyn std::error::Error>> {
        let key = TotpKey::from_hex(&HEXLOWER.encode(&random::<32>().map_err(|_| "rng")?))?;
        let user = Uuid::now_v7();
        let (mut stored, uri) = key
            .enroll(user, "tester@example.test")
            .map_err(|_| "enroll")?;
        let code = TOTP::from_url(uri)?.generate(1234567890);
        let verify = |id, data: &[u8], step| key.verify_at(id, data, &code, step, 1234567890);
        let used = verify(user, &stored, None)
            .map_err(|_| "verify")?
            .ok_or("invalid code")?;
        assert_eq!(used, 1234567890 / 30);
        assert!(matches!(verify(user, &stored, Some(used)), Ok(None)));
        assert!(verify(Uuid::now_v7(), &stored, None).is_err());
        stored[12] ^= 1;
        assert!(verify(user, &stored, None).is_err());
        Ok(())
    }
}
