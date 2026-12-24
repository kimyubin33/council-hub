//! Only local, ephemeral credentials. Never request real Google tokens in CI.
#![allow(clippy::unwrap_used)]

use super::*;
use axum::{
    Router,
    routing::{get, post},
};
use jsonwebtoken::{EncodingKey, Header, encode};
use rsa::{RsaPrivateKey, pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts};
use serde_json::Value;
use std::sync::OnceLock;
mod database;

const CLIENT: &str = "123-test.apps.googleusercontent.com";
fn signer() -> &'static RsaPrivateKey {
    static SIGNER: OnceLock<RsaPrivateKey> = OnceLock::new();
    SIGNER.get_or_init(|| RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap())
}
fn public() -> Value {
    json!({"kty":"RSA","use":"sig","alg":"RS256","kid":"local",
        "n":BASE64URL_NOPAD.encode(&signer().n().to_bytes_be()),
        "e":BASE64URL_NOPAD.encode(&signer().e().to_bytes_be())})
}
fn claims(nonce: &str) -> Value {
    json!({"iss":"https://accounts.google.com","aud":CLIENT,"sub":"sample-user",
       "nonce":nonce,"email":"planning1@example.test","email_verified":true,
       "exp":jsonwebtoken::get_current_timestamp()+120})
}
fn signed(data: &Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("local".into());
    encode(
        &header,
        data,
        &EncodingKey::from_rsa_der(signer().to_pkcs1_der().unwrap().as_bytes()),
    )
    .unwrap()
}

#[test]
fn verifies_google_identity_and_required_claims() {
    assert!(Google::new("other.invalid".into(), None).is_err());
    let google = Google::new(CLIENT.into(), None).unwrap();
    let key = DecodingKey::from_jwk(&serde_json::from_value(public()).unwrap()).unwrap();
    let verify = |token: &str| google.0.validate(token, &key, "request");
    let valid = claims("request");
    let token = signed(&valid);
    assert_eq!(verify(&token).unwrap().sub, "sample-user");
    assert!(verify(&format!("{token}x")).is_err());
    for (name, value) in [
        ("nonce", json!("different")),
        ("iss", json!("https://example.test")),
        ("aud", json!("other")),
        ("azp", json!("other")),
        ("exp", json!(1)),
        ("sub", json!("")),
        ("email_verified", json!(false)),
        ("email", Value::Null),
    ] {
        let mut bad = valid.clone();
        bad[name] = value;
        assert!(verify(&signed(&bad)).is_err(), "{name}");
    }
}

async fn mock_google() -> (Google, Arc<Mutex<String>>) {
    let token = Arc::new(Mutex::new(String::new()));
    let response = token.clone();
    let app = Router::new()
        .route("/keys", get(|| async { Json(json!({"keys":[public()]})) }))
        .route(
            "/token",
            post(move |body: String| async move {
                assert!(body.contains("grant_type=authorization_code"));
                assert!(body.contains("code_verifier="));
                assert!(body.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A24862%2F"));
                Json(json!({"id_token":response.lock().await.clone()}))
            }),
        );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let mut google = Google::new(CLIENT.into(), None).unwrap();
    Arc::get_mut(&mut google.0).unwrap().endpoints = Some((
        format!("http://{addr}/token"),
        format!("http://{addr}/keys"),
    ));
    (google, token)
}

#[tokio::test]
async fn one_use_bound_to_session_time_and_pkce() {
    let (google, token) = mock_google().await;
    *token.lock().await = signed(&claims("nonce"));
    let id = crypto::token().unwrap();
    let verifier = crypto::token().unwrap();
    let session = Some(Uuid::now_v7());
    let attempt = || Attempt {
        org: Uuid::now_v7(),
        session,
        nonce: "nonce".into(),
        device: "test".into(),
        redirect: "http://127.0.0.1:24862/".into(),
        created: Instant::now(),
        challenge: BASE64URL_NOPAD.encode(&crypto::fingerprint(&verifier)),
    };
    let proof = || Verify {
        attempt: id.clone(),
        code: "fixture".into(),
        code_verifier: verifier.clone(),
    };
    let provider = &google.0;
    for case in ["expired", "session", "pkce", "ok"] {
        let mut item = attempt();
        let mut input = proof();
        match case {
            "expired" => item.created -= LIFETIME,
            "session" => item.session = None,
            "pkce" => input.code_verifier = crypto::token().unwrap(),
            _ => {}
        }
        provider
            .pending
            .lock()
            .await
            .insert(crypto::fingerprint(&id), item);
        assert_eq!(
            provider.complete(input, session).await.is_ok(),
            case == "ok",
            "{case}"
        );
        assert!(provider.complete(proof(), session).await.is_err());
    }
}
