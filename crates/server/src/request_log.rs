use std::time::Instant;

use axum::{
    extract::{MatchedPath, Request},
    http::{HeaderValue, Method, header},
    middleware::Next,
    response::Response,
};
use core_types::ErrorCode;
use uuid::Uuid;

use crate::HttpError;

pub(super) async fn record(request: Request, next: Next) -> Result<Response, HttpError> {
    let started = Instant::now();
    let id = Uuid::now_v7().to_string();
    // Only log a route template and known verbs. Raw paths, queries, headers and
    // bodies can all contain credentials, even on a request that returns 404.
    let route = request.extensions().get::<MatchedPath>().cloned();
    let method = request.method().clone();
    let verb = match method {
        Method::GET
        | Method::HEAD
        | Method::POST
        | Method::PUT
        | Method::PATCH
        | Method::DELETE
        | Method::OPTIONS
        | Method::CONNECT
        | Method::TRACE => method.as_str(),
        _ => "OTHER",
    };
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        "x-request-id",
        id.parse().map_err(|_| HttpError(ErrorCode::Internal))?,
    );
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));

    tracing::info!(
        request_id = %id,
        method = verb,
        route = route.as_ref().map_or("unmatched", MatchedPath::as_str),
        status = response.status().as_u16(),
        duration_us = started.elapsed().as_micros() as u64,
        "http_request"
    );
    Ok(response)
}
