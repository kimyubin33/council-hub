use super::*;
use std::{
    io::{Read as _, Write},
    net::TcpListener,
    thread,
};

type Test = Result<(), Box<dyn std::error::Error>>;

fn space() -> Workspace {
    let org = OrgId::generate();
    let user = UserId::generate();
    let term = TermId::generate();
    serde_json::from_value(json!({
        "terms":[{"term_id":term,"name":"시험","role":"PRESIDENT","archived":false}],
        "profile":{"member":{"org_id":org,"user_id":user,"term_id":term,"role":"PRESIDENT","department_id":null,"archived":false},
          "read_only":false,"menus":["rooms","reviews"]},"rooms":[]
    })).unwrap()
}
fn respond(listener: TcpListener, values: Vec<(u16, Value)>) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, value) in values {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0; 4096];
            let n = stream.read(&mut buf).unwrap();
            requests.push(
                String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned(),
            );
            let body = value.to_string();
            write!(stream,"HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        requests
    })
}
fn server(addr: std::net::SocketAddr, w: &Workspace) -> Server {
    Server {
        root: format!("http://{addr}/api/v1"),
        http: Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap(),
        org: w.profile.member.org_id,
    }
}
#[tokio::test]
async fn outage_uses_exact_cached_get_and_never_queues_writes() -> Test {
    let w = space();
    let ch = Channel::open(&w).await;
    let socket = TcpListener::bind("127.0.0.1:0")?;
    let server = server(socket.local_addr()?, &w);
    let bg = respond(socket, vec![(200, json!({"title":"마지막 기록"}))]);
    let query = || server.get("records?q=one", "test");
    ch.request(query(), true).await?;
    bg.join().unwrap();
    let data = ch.request(query(), true).await?.json::<Value>().await?;
    assert_eq!(data["title"], "마지막 기록");
    assert!(ch.is_offline().await);
    assert_eq!(
        ch.request(server.get("records?q=two", "test"), true)
            .await
            .unwrap_err(),
        MISS
    );
    assert_eq!(
        ch.request(server.http.post(format!("{}/documents", server.root)), true)
            .await
            .unwrap_err(),
        BLOCKED
    );
    assert_eq!(ch.request(query(), false).await.unwrap_err(), BLOCKED);
    let other = Channel::open(&w).await;
    assert_eq!(other.request(query(), true).await.unwrap_err(), MISS);
    Ok(())
}
#[tokio::test]
async fn reconnect_checks_rights_before_reading_latest_snapshot() -> Test {
    let w = space();
    let m = w.profile.member;
    let socket = TcpListener::bind("127.0.0.1:0")?;
    let server = server(socket.local_addr()?, &w);
    let ch = Channel::open(&w).await;
    let url = Url::parse(&format!("{}/records?q=one", server.root))?;
    {
        let mut s = ch.store.lock().await;
        s.save(url, 1, br#"{"value":1}"#).await;
        s.offline = true;
    }
    let bg = respond(
        socket,
        vec![
            (200, json!({"terms":w.terms})),
            (200, json!(w.profile)),
            (200, json!({"rooms":[]})),
            (200, json!({"value":2})),
        ],
    );
    let result = ch
        .probe(&server, "test", m.user_id, m.term_id, true)
        .await?;
    assert_eq!(result["reconnected"], true);
    assert_eq!(result["synced"], 1);
    let requests = bg.join().unwrap();
    assert_eq!(requests.len(), 4);
    for (r, p) in requests.iter().zip(["terms", "me", "rooms", "records"]) {
        assert!(r.starts_with(&format!("GET /api/v1/{p}")));
    }
    let updated = ch
        .request(server.get("records?q=one", "test"), true)
        .await?
        .json::<Value>()
        .await?;
    assert_eq!(updated["value"], 2);
    Ok(())
}
#[tokio::test]
async fn changed_grants_revoke_cache_before_replay() -> Test {
    let w = space();
    let m = w.profile.member;
    let socket = TcpListener::bind("127.0.0.1:0")?;
    let server = server(socket.local_addr()?, &w);
    let ch = Channel::open(&w).await;
    {
        let mut s = ch.store.lock().await;
        s.save(Url::parse(&format!("{}/hub", server.root))?, 1, b"{}")
            .await;
        s.offline = true;
    }
    let mut profile = json!(w.profile);
    profile["menus"] = json!([]);
    let bg = respond(
        socket,
        vec![(200, json!({"terms":w.terms})), (200, profile)],
    );
    assert_eq!(
        ch.probe(&server, "test", m.user_id, m.term_id, true)
            .await
            .unwrap_err(),
        REVOKED
    );
    assert_eq!(bg.join().unwrap().len(), 2);
    assert_eq!(
        ch.request(server.get("hub", "test"), true)
            .await
            .unwrap_err(),
        REVOKED
    );
    assert!(ch.store.lock().await.cache.is_none());
    Ok(())
}
#[tokio::test]
async fn server_denial_is_never_an_offline_result() -> Test {
    let w = space();
    for code in [401, 403, 404, 500] {
        let ch = Channel::open(&w).await;
        let socket = TcpListener::bind("127.0.0.1:0")?;
        let server = server(socket.local_addr()?, &w);
        let bg = respond(socket, vec![(200, json!({"id":1})), (code, json!({}))]);
        ch.request(server.get("hub", "test"), true).await?;
        let result = ch.request(server.get("hub", "test"), true).await;
        if code == 401 {
            assert_eq!(result.unwrap_err(), EXPIRED);
        } else {
            assert_eq!(result?.status().as_u16(), code);
        }
        bg.join().unwrap();
        assert!(!ch.is_offline().await);
    }
    Ok(())
}
