use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};

use axum::{body::Body, http::Request};
use serde_json::Value;
use tower::ServiceExt;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("capture failed"))?
            .write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn request_log_correlates_responses_without_recording_private_input()
-> Result<(), Box<dyn std::error::Error>> {
    let captured = Capture::default();
    let output = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(move || output.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let request = Request::post("/api/v1/private-path?token=private-query")
        .header("authorization", "Bearer private-token")
        .header("x-request-id", "private-supplied-id")
        .body(Body::from("private-body"))?;
    let response = server::router(None).oneshot(request).await?;

    let bytes = captured.0.lock().map_err(|_| "capture failed")?;
    assert!(!std::str::from_utf8(&bytes)?.contains("private-"));
    let entry: Value = serde_json::from_slice(&bytes)?;
    let fields = &entry["fields"];
    assert_eq!(
        fields["request_id"],
        response.headers()["x-request-id"].to_str()?
    );
    assert_eq!(fields["method"], "POST");
    assert_eq!(fields["route"], "unmatched");
    assert_eq!(fields["status"], 404);
    assert!(fields["duration_us"].is_u64());
    Ok(())
}
