//! Keep OAuth secrets, the PKCE verifier and the browser callback out of the webview.
use super::{BAD_DATA, EXPIRED, Login, NETWORK, Server};
use data_encoding::BASE64URL_NOPAD;
use reqwest::{RequestBuilder, Url};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{Mutex, Notify},
};
type Result<T> = std::result::Result<T, &'static str>;
static FLOW: Mutex<()> = Mutex::const_new(());
static CANCEL: Notify = Notify::const_new();
const CANCELLED: &str = "Google 로그인을 취소했습니다.";
const NOT_READY: &str = "Google 로그인을 시작할 수 없습니다. 서버 설정을 확인해 주세요.";

fn random() -> Result<String> {
    let mut buf = [0; 32];
    SystemRandom::new().fill(&mut buf).map_err(|_| NOT_READY)?;
    Ok(BASE64URL_NOPAD.encode(&buf))
}

fn callback(request: &str, port: u16, state: &str) -> Option<Result<String>> {
    let mut lines = request.split("\r\n");
    let target = lines
        .next()?
        .strip_prefix("GET /?")?
        .strip_suffix(" HTTP/1.1")?;
    let mut hosts = lines
        .filter_map(|s| s.split_once(':'))
        .filter(|(k, _)| k.eq_ignore_ascii_case("host"));
    if hosts.next()?.1.trim() != format!("127.0.0.1:{port}") || hosts.next().is_some() {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1/?{target}")).ok()?;
    let mut received = None;
    let mut code = None;
    let mut denied = false;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "state" if received.is_none() => received = Some(v),
            "code" if code.is_none() => code = Some(v.into_owned()),
            "state" | "code" => return None,
            "error" => denied = true,
            _ => {}
        }
    }
    if received.as_deref() != Some(state) {
        return None;
    }
    if denied {
        return Some(Err(CANCELLED));
    }
    Some(Ok(code.filter(|v| !v.is_empty() && v.len() <= 2048)?))
}

async fn read_callback(
    socket: &mut tokio::net::TcpStream,
    port: u16,
    state: &str,
) -> Option<Result<String>> {
    let mut buf = [0u8; 8192];
    let mut n = 0;
    while n < buf.len() {
        let count = socket.read(&mut buf[n..]).await.ok()?;
        if count == 0 {
            return None;
        }
        n += count;
        if buf[..n].windows(4).any(|x| x == b"\r\n\r\n") {
            return callback(std::str::from_utf8(&buf[..n]).ok()?, port, state);
        }
    }
    None
}

async fn wait_for_browser(listener: TcpListener, port: u16, state: &str) -> Result<String> {
    loop {
        let (mut socket, peer) = listener.accept().await.map_err(|_| NOT_READY)?;
        if !peer.ip().is_loopback() {
            continue;
        }
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            read_callback(&mut socket, port, state),
        )
        .await
        .ok()
        .flatten();
        let (status, body) = if result.is_some() {
            (
                "200 OK",
                "학생회 업무실로 돌아가 결과를 확인하세요. 이 창을 닫아도 됩니다.",
            )
        } else {
            ("400 Bad Request", "유효하지 않은 로그인 요청입니다.")
        };
        let message = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(message.as_bytes()).await;
        if let Some(done) = result {
            return done;
        }
    }
}

async fn browser(server: &Server, token: Option<&str>) -> Result<RequestBuilder> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| NOT_READY)?;
    let port = listener.local_addr().map_err(|_| NOT_READY)?.port();
    let redirect = format!("http://127.0.0.1:{port}/");
    let verifier = random()?;
    let challenge =
        BASE64URL_NOPAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()).as_ref());
    let state = random()?;
    let base = if token.is_some() {
        "auth/google/link"
    } else {
        "auth/google"
    };
    let post = |path: &str| {
        let req = server.http.post(format!("{}/{base}/{path}", server.root));
        if let Some(t) = token {
            req.bearer_auth(t)
        } else {
            req
        }
    };
    let start = post("start")
        .json(&json!({
            "org_id":server.org,
            "port":port,
            "code_challenge":challenge,
            "device_name":"학생회 데스크톱"
        }))
        .send()
        .await
        .map_err(|_| NETWORK)?;
    if !start.status().is_success() {
        return Err(NOT_READY);
    }
    let data: Value = start.json().await.map_err(|_| BAD_DATA)?;
    let field = |key: &str| data[key].as_str().ok_or(BAD_DATA);
    let mut url =
        Url::parse("https://accounts.google.com/o/oauth2/v2/auth").map_err(|_| NOT_READY)?;
    url.query_pairs_mut().extend_pairs([
        ("client_id", field("client_id")?),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", "openid email"),
        ("nonce", field("nonce")?),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ]);
    webbrowser::open(url.as_str()).map_err(|_| "기본 브라우저를 열지 못했습니다.")?;
    let code = wait_for_browser(listener, port, &state).await?;
    Ok(post("verify")
        .timeout(Duration::from_secs(20))
        .json(&json!({
            "attempt":field("attempt")?,"code":code,"code_verifier":verifier
        })))
}
pub(super) async fn authorize(server: &Server, token: Option<&str>) -> Result<RequestBuilder> {
    let _guard = FLOW
        .try_lock()
        .map_err(|_| "이미 Google 로그인이 진행 중입니다.")?;
    tokio::select! {
        _=CANCEL.notified()=>Err(CANCELLED),
        result=tokio::time::timeout(Duration::from_secs(160),browser(server,token))=>
            result.map_err(|_|"Google 로그인 시간이 만료됐습니다. 다시 시도해 주세요.")?,
    }
}
pub(super) fn setup_key(uri: &str) -> Result<String> {
    let url = Url::parse(uri).map_err(|_| BAD_DATA)?;
    if url.scheme() != "otpauth" || url.host_str() != Some("totp") {
        return Err(BAD_DATA);
    }
    url.query_pairs()
        .find_map(|(k, v)| (k == "secret").then(|| v.into_owned()))
        .filter(|v| v.len() == 32 && data_encoding::BASE32_NOPAD.decode(v.as_bytes()).is_ok())
        .ok_or(BAD_DATA)
}
#[tauri::command]
pub async fn google_cancel(window: tauri::Window, login: tauri::State<'_, Login>) -> Result<()> {
    if window.label() == "main" {
        CANCEL.notify_waiters();
        let token = if let Ok(mut session) = login.session.try_lock() {
            session.enrollment = None;
            session.team.take()
        } else {
            None
        };
        if let (Some(server), Some(t)) = (&login.server, token) {
            let _ = server
                .http
                .post(format!("{}/enrollment/logout", server.root))
                .bearer_auth(t)
                .send()
                .await;
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn google_available(login: tauri::State<'_, Login>) -> Result<bool> {
    let Some(s) = &login.server else {
        return Ok(false);
    };
    let Ok(res) = s.http.get(format!("{}/auth/google", s.root)).send().await else {
        return Ok(false);
    };
    Ok(res.status().is_success()
        && res
            .json::<Value>()
            .await
            .is_ok_and(|v| v["enabled"] == true))
}
#[tauri::command]
pub async fn google_link(window: tauri::Window, login: tauri::State<'_, Login>) -> Result<bool> {
    if window.label() != "main" {
        return Err(EXPIRED);
    }
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let token = login.session.lock().await.token.clone().ok_or(EXPIRED)?;
    let res = authorize(server, Some(&token))
        .await?
        .send()
        .await
        .map_err(|_| NETWORK)?;
    match res.status() {
        reqwest::StatusCode::OK if res.json::<Value>().await.is_ok_and(|v| v["linked"] == true) => {
            Ok(true)
        }
        reqwest::StatusCode::CONFLICT => {
            Err("이미 연결된 계정입니다. 기존 연결은 변경되지 않았습니다.")
        }
        reqwest::StatusCode::FORBIDDEN => {
            Err("기존 부장 계정으로 다시 로그인한 뒤 5분 안에 같은 이메일로 연결하세요.")
        }
        _ => Err("Google 계정을 연결하지 못했습니다. 로그인 상태를 확인하세요."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_only_returns_the_manual_key() {
        let key = "A".repeat(32);
        assert_eq!(
            setup_key(&format!("otpauth://totp/test?secret={key}&issuer=test")),
            Ok(key)
        );
        assert!(setup_key("otpauth://totp/test?secret=bad").is_err());
        assert!(setup_key("https://example.test/?secret=bad").is_err());
    }
    #[test]
    fn callback_checks_loopback_state_and_duplicates() {
        let parse = |s: &str| {
            callback(
                &format!("GET /?{s} HTTP/1.1\r\nHost: 127.0.0.1:25000\r\n\r\n"),
                25000,
                "correct",
            )
        };
        assert_eq!(
            parse("code=test%2B123&state=correct"),
            Some(Ok("test+123".into()))
        );
        assert_eq!(
            parse("error=access_denied&state=correct"),
            Some(Err(CANCELLED))
        );
        for bad in [
            "code=test",
            "state=wrong&code=test",
            "state=correct&code=x&code=y",
            "code=x&state=correct&state=correct",
        ] {
            assert_eq!(parse(bad), None);
        }
        assert_eq!(
            callback(
                "GET /?code=x&state=correct HTTP/1.1\r\nHost: other.test\r\n\r\n",
                25000,
                "correct"
            ),
            None
        );
    }
    #[tokio::test]
    async fn only_a_valid_return_finishes_the_listener() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| NOT_READY)?;
        let addr = listener.local_addr().map_err(|_| NOT_READY)?;
        let receive = tokio::spawn(wait_for_browser(listener, addr.port(), "example"));
        for state in ["wrong", "example"] {
            let mut socket = tokio::net::TcpStream::connect(addr)
                .await
                .map_err(|_| NOT_READY)?;
            socket
                .write_all(
                    format!("GET /?code=abc&state={state} HTTP/1.1\r\nHost: {addr}\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .map_err(|_| NOT_READY)?;
            let mut response = String::new();
            socket
                .read_to_string(&mut response)
                .await
                .map_err(|_| NOT_READY)?;
            assert!(!response.contains("abc"));
            assert!(response.starts_with(if state == "example" {
                "HTTP/1.1 200"
            } else {
                "HTTP/1.1 400"
            }));
        }
        assert_eq!(receive.await.map_err(|_| NOT_READY)??, "abc");
        Ok(())
    }
}
