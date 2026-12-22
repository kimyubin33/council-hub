//! The native session owns the socket. Bearer credentials never cross IPC.
use super::*;
use core_types::NotificationId;
use futures_util::StreamExt;
use tokio::{net::TcpStream, sync::oneshot, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{
        Message, client::IntoClientRequest, handshake::client::Request, protocol::WebSocketConfig,
    },
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Default)]
pub(super) struct Stream {
    socket: Option<Socket>,
    cancel: Option<oneshot::Sender<()>>,
}

fn handshake(server: &Server, term: TermId, token: &str) -> Result<Request, &'static str> {
    let origin = server.root.strip_suffix("/api/v1").ok_or(BAD_DATA)?;
    let base = origin.replacen("http", "ws", 1);
    let mut request = format!("{base}/ws?term_id={term}")
        .into_client_request()
        .map_err(|_| BAD_DATA)?;
    let mut value =
        tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| BAD_DATA)?;
    value.set_sensitive(true);
    request.headers_mut().insert("Authorization", value);
    Ok(request)
}

async fn receive(
    existing: Option<Socket>,
    request: Request,
) -> Result<(Socket, &'static str), &'static str> {
    let mut socket = if let Some(socket) = existing {
        socket
    } else {
        let config = WebSocketConfig::default()
            .max_message_size(Some(1024))
            .max_frame_size(Some(1024));
        #[cfg(all(target_os = "android", debug_assertions))]
        let connector = crate::trial::tls()
            .map_err(|_| NETWORK)?
            .map(|cfg| tokio_tungstenite::Connector::Rustls(cfg.into()));
        #[cfg(not(all(target_os = "android", debug_assertions)))]
        let connector = None;
        timeout(
            Duration::from_secs(10),
            connect_async_tls_with_config(request, Some(config), false, connector),
        )
        .await
        .map_err(|_| NETWORK)?
        .map_err(|_| NETWORK)?
        .0
    };
    loop {
        let message = timeout(Duration::from_secs(40), socket.next())
            .await
            .map_err(|_| NETWORK)?
            .ok_or(NETWORK)?
            .map_err(|_| NETWORK)?;
        match message {
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Text(text) => {
                let data: Value = serde_json::from_str(&text).map_err(|_| BAD_DATA)?;
                let event = match data["event"].as_str() {
                    Some("notification.sync") => "sync",
                    Some("notification.created") => "created",
                    Some("notification.updated") => "updated",
                    Some("chat.updated") => "chat",
                    _ => return Err(BAD_DATA),
                };
                return Ok((socket, event));
            }
            _ => return Err(NETWORK),
        }
    }
}

#[tauri::command]
pub async fn wait_for_notification(
    login: tauri::State<'_, Login>,
    term_id: TermId,
) -> Result<&'static str, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let (cancel, mut stopped) = oneshot::channel();
    let (request, existing) = {
        let mut state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        let request = handshake(server, term_id, state.token.as_deref().ok_or(EXPIRED)?)?;
        state.stream.cancel = Some(cancel);
        (request, state.stream.socket.take())
    };
    // Replacing credentials, changing terms or starting a new subscription drops
    // the sender. Do not hold the session mutex during the network wait.
    let (socket, event) = tokio::select! {
        _=&mut stopped=>return Err(REVOKED),
        result=receive(existing,request)=>result?,
    };
    let mut state = login.session.lock().await;
    if state.term != Some(term_id) || stopped.try_recv() != Err(oneshot::error::TryRecvError::Empty)
    {
        return Err(REVOKED);
    }
    state.stream.socket = Some(socket);
    Ok(event)
}

#[tauri::command]
pub async fn notifications(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    read: Option<NotificationId>,
) -> Result<Value, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let (token, channel) = {
        let state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        (state.token.clone().ok_or(EXPIRED)?, state.channel()?)
    };
    if let Some(id) = read {
        let response: Value = decode(
            channel
                .request(
                    server
                        .http
                        .patch(format!("{}/notifications/{id}/read", server.root))
                        .query(&[("term_id", term_id)])
                        .bearer_auth(&token),
                    false,
                )
                .await?,
        )
        .await?;
        if response["id"] != json!(id) || response["read"] != true {
            return Err(BAD_DATA);
        }
    }
    let inbox: Value = decode(
        channel
            .request(
                server
                    .get("notifications", &token)
                    .query(&[("term_id", term_id)]),
                true,
            )
            .await?,
    )
    .await?;
    let state = login.session.lock().await;
    if state.term != Some(term_id) || state.token.as_ref() != Some(&token) {
        return Err(REVOKED);
    }
    Ok(inbox)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn native_receiver_reuses_socket_and_handles_keepalive()
    -> Result<(), Box<dyn std::error::Error>> {
        use futures_util::SinkExt;
        use tokio::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let server = Server {
            root: format!("http://{}/api/v1", listener.local_addr()?),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let task = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await?;
            let mut stream = tokio_tungstenite::accept_async(tcp).await?;
            stream
                .send(Message::text(r#"{"event":"notification.sync"}"#))
                .await?;
            stream.send(Message::Ping(Default::default())).await?;
            assert!(matches!(stream.next().await, Some(Ok(Message::Pong(_)))));
            stream
                .send(Message::text(r#"{"event":"notification.created"}"#))
                .await?;
            Ok::<_, tokio_tungstenite::tungstenite::Error>(())
        });
        let request = handshake(&server, TermId::generate(), "example")?;
        let wait = Duration::from_secs(5);
        let (socket, event) = timeout(wait, receive(None, request.clone())).await??;
        assert_eq!(event, "sync");
        let (_, event) = timeout(wait, receive(Some(socket), request)).await??;
        assert_eq!(event, "created");
        timeout(wait, task).await???;
        Ok(())
    }

    #[test]
    fn ws_uses_the_configured_origin_and_a_sensitive_header() {
        let term = TermId::generate();
        for (base, scheme) in [
            ("http://127.0.0.1:3000", "ws://127.0.0.1:3000"),
            ("https://school.test", "wss://school.test"),
        ] {
            let server = Server {
                root: format!("{base}/api/v1"),
                org: OrgId::generate(),
                http: Client::new(),
            };
            let Ok(request) = handshake(&server, term, "example") else {
                panic!("handshake")
            };
            assert_eq!(
                request.uri().to_string(),
                format!("{scheme}/ws?term_id={term}")
            );
            assert_eq!(request.headers()["authorization"], "Bearer example");
            assert!(request.headers()["authorization"].is_sensitive());
        }
    }
}
