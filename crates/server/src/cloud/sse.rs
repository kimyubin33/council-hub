//! SSE records can span TCP chunks and UTF-8 code points. Only text deltas
//! and final metering fields cross this boundary, never a raw provider event.
use super::Rates;
use ProviderError::{Interrupted, InvalidResponse as Invalid};
use ai::{Event, Provider, ProviderError, Response, Usage};
use futures_util::{StreamExt, stream};
use serde_json::Value;
use std::collections::VecDeque;

type Result<T> = std::result::Result<T, ProviderError>;

pub(super) fn decode(
    response: reqwest::Response,
    provider: Provider,
    rates: Rates,
) -> Response<'static> {
    let parser = Parser::new(provider, rates);
    stream::try_unfold(
        (response, parser),
        |(mut response, mut parser)| async move {
            loop {
                if let Some(event) = parser.events.pop_front() {
                    return Ok(Some((event, (response, parser))));
                }
                if parser.done {
                    return Ok(None);
                }
                let chunk = response
                    .chunk()
                    .await
                    .map_err(|_| Interrupted)?
                    .ok_or(Interrupted)?;
                parser.feed(&chunk)?;
            }
        },
    )
    .boxed()
}

struct Parser {
    provider: Provider,
    rates: Rates,
    line: Vec<u8>,
    data: Vec<u8>,
    bytes: usize,
    events: VecDeque<Event>,
    input: Option<u32>,
    output: Option<u32>,
    stopped: bool,
    done: bool,
}
fn count(v: &Value) -> Result<u32> {
    v.as_u64().and_then(|n| n.try_into().ok()).ok_or(Invalid)
}
impl Parser {
    fn new(provider: Provider, rates: Rates) -> Self {
        Self {
            provider,
            rates,
            line: vec![],
            data: vec![],
            bytes: 0,
            events: VecDeque::new(),
            input: None,
            output: None,
            stopped: false,
            done: false,
        }
    }

    fn feed(&mut self, chunk: &[u8]) -> Result<()> {
        self.bytes = self.bytes.checked_add(chunk.len()).ok_or(Invalid)?;
        if self.bytes > 4 * 1024 * 1024 {
            return Err(Invalid);
        }
        for &b in chunk {
            if self.done {
                break;
            }
            if b != b'\n' {
                self.line.push(b);
                continue;
            }
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() && !self.data.is_empty() {
                let json: Value = serde_json::from_slice(&self.data).map_err(|_| Invalid)?;
                self.data.clear();
                self.event(&json)?;
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                self.data.extend_from_slice(data);
                self.data.push(b'\n');
            }
            self.line.clear();
        }
        Ok(())
    }

    fn text(&mut self, value: &Value) -> Result<()> {
        let part = value.as_str().ok_or(Invalid)?;
        if !part.is_empty() {
            self.events.push_back(Event::Text(part.to_owned()));
        }
        Ok(())
    }

    fn end(&mut self, input: u32, output: u32) -> Result<()> {
        let cost = self.rates.cost(input, output).ok_or(Invalid)?;
        self.events.push_back(Event::Finished(Usage {
            input_tokens: input,
            output_tokens: output,
            cost,
        }));
        self.done = true;
        Ok(())
    }

    fn event(&mut self, v: &Value) -> Result<()> {
        if !v.is_object() || !v["error"].is_null() || v["type"] == "error" {
            return Err(Invalid);
        }
        let kind = v["type"].as_str();
        match self.provider {
            Provider::OpenAi => match kind {
                Some("response.output_text.delta") => self.text(&v["delta"])?,
                Some("response.completed") if v["response"]["status"] == "completed" => {
                    let u = &v["response"]["usage"];
                    self.end(count(&u["input_tokens"])?, count(&u["output_tokens"])?)?;
                }
                Some("response.failed" | "response.incomplete" | "response.completed") => {
                    return Err(Interrupted);
                }
                _ => {}
            },
            Provider::Anthropic => match kind {
                Some("message_start") => {
                    let u = &v["message"]["usage"];
                    let mut n = count(&u["input_tokens"])?;
                    for key in ["cache_creation_input_tokens", "cache_read_input_tokens"] {
                        if !u[key].is_null() {
                            n = n.checked_add(count(&u[key])?).ok_or(Invalid)?;
                        }
                    }
                    self.input = Some(n);
                }
                Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
                    self.text(&v["delta"]["text"])?;
                }
                Some("message_delta") => {
                    self.output = Some(count(&v["usage"]["output_tokens"])?);
                    if let Some(stop) = v["delta"]["stop_reason"].as_str() {
                        if !matches!(stop, "end_turn" | "stop_sequence") {
                            return Err(Interrupted);
                        }
                        self.stopped = true;
                    }
                }
                Some("message_stop") => {
                    if !self.stopped {
                        return Err(Interrupted);
                    }
                    self.end(self.input.ok_or(Invalid)?, self.output.ok_or(Invalid)?)?;
                }
                _ => {}
            },
            Provider::Google => {
                let candidate = &v["candidates"][0];
                if !v["promptFeedback"]["blockReason"].is_null() {
                    return Err(Invalid);
                }
                if let Some(parts) = candidate["content"]["parts"].as_array() {
                    for part in parts {
                        if part["thought"] != true && !part["text"].is_null() {
                            self.text(&part["text"])?;
                        }
                    }
                }
                if let Some(reason) = candidate["finishReason"].as_str() {
                    if reason != "STOP" {
                        return Err(Interrupted);
                    }
                    self.stopped = true;
                }
                let u = &v["usageMetadata"];
                if self.stopped && !u.is_null() {
                    let input = count(&u["promptTokenCount"])?;
                    let output = if u["totalTokenCount"].is_null() {
                        let ordinary = count(&u["candidatesTokenCount"])?;
                        let thoughts = if u["thoughtsTokenCount"].is_null() {
                            0
                        } else {
                            count(&u["thoughtsTokenCount"])?
                        };
                        ordinary.checked_add(thoughts).ok_or(Invalid)?
                    } else {
                        count(&u["totalTokenCount"])?
                            .checked_sub(input)
                            .ok_or(Invalid)?
                    };
                    self.end(input, output)?;
                }
            }
            Provider::Ollama => return Err(Invalid),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::Money;

    #[test]
    fn byte_boundaries_crlf_and_multiline_data_preserve_korean_text() -> Result<()> {
        let rates = Rates::new(
            Money::new(1).map_err(|_| Invalid)?,
            Money::new(1).map_err(|_| Invalid)?,
        )
        .ok_or(Invalid)?;
        let mut p = Parser::new(Provider::OpenAi, rates);
        let frame = ": keep-alive\r\n\r\nevent: response.output_text.delta\r\ndata: {\"type\":\"response.output_text.delta\",\r\ndata: \"delta\":\"안녕하세요\"}\r\n\r\n";
        for b in frame.as_bytes().chunks(1) {
            p.feed(b)?;
        }
        assert!(matches!(p.events.pop_front(), Some(Event::Text(s)) if s=="안녕하세요"));
        assert!(!p.done);
        assert_eq!(p.feed(b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n"), Err(Invalid));
        Ok(())
    }
}
