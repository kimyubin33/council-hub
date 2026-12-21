//! A structured answer stays private until usage and references are checked.
use super::*;

pub(super) const INVALID_DRAFT: HttpError = HttpError(ErrorCode::AiInvalidDraft);

pub(super) async fn complete(
    a: Actor,
    auth: Auth,
    cloud: Cloud,
    call: Call,
    key: &str,
    request: ai::Request,
) -> AuthResult<(ai::Model, String)> {
    let task = request.task();
    let (provider, rates) = cloud.get(key).ok_or(DISABLED)?;
    let model = provider.model().clone();
    reserve(
        a,
        call,
        &model,
        task,
        rates.reserve(&request).ok_or(INVALID)?,
    )
    .await?;
    let (tx, mut rx) = mpsc::channel(8);
    let run = tokio::spawn(async move {
        let usage = PgUsage::new(auth.pool);
        ai::run_reserved(provider.as_ref(), &usage, call, request, tx).await
    });
    // Quarantine every fragment until the last token and billing confirmation.
    let mut text = String::new();
    while let Some(part) = rx.recv().await {
        if text.len() + part.len() > 32 * 1024 {
            return Err(INVALID_DRAFT);
        }
        text.push_str(&part);
    }
    run.await
        .map_err(|_| INTERNAL)?
        .map_err(|_| HttpError(ErrorCode::ServiceUnavailable))?;
    Ok((model, text))
}

pub(super) fn parse<T: serde::de::DeserializeOwned>(raw: &str) -> AuthResult<T> {
    let text = raw.trim();
    let json = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(text);
    serde_json::from_str(json).map_err(|_| INVALID_DRAFT)
}
pub(super) fn verify(text: &str, max: usize) -> AuthResult<()> {
    if text.trim().is_empty()
        || text.chars().count() > max
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err(INVALID_DRAFT);
    }
    if ai::amounts::mentions_amount(text) {
        return Err(HttpError(ErrorCode::AiAmountUnverified));
    }
    Ok(())
}
