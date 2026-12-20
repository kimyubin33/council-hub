use super::*;
use futures_util::StreamExt;
use tokio::sync::mpsc::Sender;

/// Stream provisional text to a bounded consumer. Only a successful return
/// confirms completion. Consumers must still apply any required output checks.
/// Close the receiver to stop a slow or silent provider, and await this task.
pub async fn run(
    provider: &dyn AiProvider,
    log: &dyn UsageLog,
    call: Call,
    request: Request,
    output: Sender<String>,
) -> Result<Usage, Error> {
    let model = provider.model();
    if request.task().route() != model.provider().route() {
        return Err(Error::WrongRoute);
    }
    if output.is_closed() {
        return Err(Error::Cancelled);
    }
    log.begin(call, request.task(), model)
        .await
        .map_err(Error::Begin)?;
    run_reserved(provider, log, call, request, output).await
}

/// For servers that atomically reserve the call and its budget in an
/// authorized transaction. The caller must have committed the pending row.
pub async fn run_reserved(
    provider: &dyn AiProvider,
    log: &dyn UsageLog,
    call: Call,
    request: Request,
    output: Sender<String>,
) -> Result<Usage, Error> {
    if request.task().route() != provider.model().provider().route() {
        return Err(Error::WrongRoute);
    }
    let outcome = tokio::select! {
        biased;
        _ = output.closed() => Outcome::Cancelled,
        result = forward(provider, request, &output) => result.unwrap_or_else(Outcome::Failed),
    };
    log.finish(call, outcome)
        .await
        .map_err(|cause| Error::Finish { cause, outcome })?;
    match outcome {
        Outcome::Completed(usage) => Ok(usage),
        Outcome::Failed(error) => Err(Error::Provider(error)),
        Outcome::Cancelled => Err(Error::Cancelled),
    }
}

async fn forward(
    provider: &dyn AiProvider,
    request: Request,
    output: &Sender<String>,
) -> Result<Outcome, ProviderError> {
    let mut stream = provider.stream(request).await?;
    while let Some(event) = stream.next().await {
        match event? {
            Event::Text(part) => {
                if part.is_empty() {
                    return Err(ProviderError::InvalidResponse);
                }
                if output.send(part).await.is_err() {
                    return Ok(Outcome::Cancelled);
                }
            }
            Event::Finished(usage) => {
                if provider.model().provider().route() == Route::Local && usage.cost != Money::ZERO
                {
                    return Err(ProviderError::InvalidResponse);
                }
                return Ok(Outcome::Completed(usage));
            }
        }
    }
    Err(ProviderError::Interrupted)
}
