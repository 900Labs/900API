use crate::websocket::{finish_connection, with_current, Connections, SessionConnection};
use futures_util::StreamExt;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use thiserror::Error;
use tokio::sync::oneshot;

#[derive(Debug, Error)]
pub enum SseError {
    #[error("SSE error: {0}")]
    Sse(String),
    #[error("Connection not found: {0}")]
    NotFound(String),
    #[error("Connection already exists: {0}")]
    AlreadyExists(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SseEvent {
    pub id: String,
    pub event_type: String, // "message" or custom event name
    pub data: String,
    pub retry: Option<u64>,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SseConnectionState {
    pub id: String,
    pub url: String,
    pub status: String, // "connecting" | "connected" | "disconnected" | "error"
    pub error: Option<String>,
    pub event_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DecodedSseEvent {
    event_type: String,
    data: String,
    id: Option<String>,
    retry: Option<u64>,
}

#[derive(Default)]
struct SseDecoder {
    buffer: Vec<u8>,
    event_type: String,
    data: String,
    has_data: bool,
    event_id: Option<String>,
    retry: Option<u64>,
}

impl SseDecoder {
    const MAX_BUFFER_BYTES: usize = 1024 * 1024;
    const MAX_EVENT_BYTES: usize = 1024 * 1024;

    fn push(&mut self, chunk: &[u8]) -> Result<Vec<DecodedSseEvent>, SseError> {
        if self.buffer.len() + chunk.len() > Self::MAX_BUFFER_BYTES {
            return Err(SseError::Sse(format!(
                "SSE stream sent {} bytes without a line break (limit {} bytes)",
                self.buffer.len() + chunk.len(),
                Self::MAX_BUFFER_BYTES
            )));
        }
        self.buffer.extend_from_slice(chunk);
        self.drain_lines(false)
    }

    fn finish(&mut self) -> Result<Vec<DecodedSseEvent>, SseError> {
        let events = self.drain_lines(true);
        self.buffer.clear();
        self.reset_event();
        events
    }

    fn drain_lines(&mut self, finish: bool) -> Result<Vec<DecodedSseEvent>, SseError> {
        let mut events = Vec::new();
        let mut start = 0;
        while let Some(offset) = self.buffer[start..]
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'))
        {
            let end = start + offset;
            let delimiter = self.buffer[end];
            if !finish && delimiter == b'\r' && end + 1 == self.buffer.len() {
                break;
            }

            let line = String::from_utf8_lossy(&self.buffer[start..end]).into_owned();
            let crlf = delimiter == b'\r' && self.buffer.get(end + 1) == Some(&b'\n');
            start = end + if crlf { 2 } else { 1 };
            if let Some(event) = self.process_line(&line)? {
                events.push(event);
            }
        }
        self.buffer.drain(..start);
        Ok(events)
    }

    fn process_line(&mut self, line: &str) -> Result<Option<DecodedSseEvent>, SseError> {
        if line.is_empty() {
            return Ok(self.dispatch_event());
        }
        if line.starts_with(':') {
            return Ok(None);
        }

        let (field, value) = line
            .split_once(':')
            .map(|(field, value)| (field, value.strip_prefix(' ').unwrap_or(value)))
            .unwrap_or((line, ""));
        match field {
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "event" => self.event_type = value.to_string(),
            "id" if !value.contains('\0') => self.event_id = Some(value.to_string()),
            "retry" if value.chars().all(|character| character.is_ascii_digit()) => {
                self.retry = value.parse().ok();
            }
            _ => {}
        }
        let event_bytes =
            self.data.len() + self.event_type.len() + self.event_id.as_ref().map_or(0, String::len);
        if event_bytes > Self::MAX_EVENT_BYTES {
            return Err(SseError::Sse(format!(
                "SSE event exceeds the {}-byte limit",
                Self::MAX_EVENT_BYTES
            )));
        }
        Ok(None)
    }

    fn dispatch_event(&mut self) -> Option<DecodedSseEvent> {
        if !self.has_data {
            self.reset_event();
            return None;
        }

        let event = DecodedSseEvent {
            event_type: if self.event_type.is_empty() {
                "message".to_string()
            } else {
                std::mem::take(&mut self.event_type)
            },
            data: std::mem::take(&mut self.data),
            id: self.event_id.take(),
            retry: self.retry.take(),
        };
        self.has_data = false;
        Some(event)
    }

    fn reset_event(&mut self) {
        self.event_type.clear();
        self.data.clear();
        self.has_data = false;
        self.event_id = None;
        self.retry = None;
    }
}

pub(crate) type SseManager = Connections<SseConnectionState, ()>;

pub(crate) fn create_sse_manager() -> SseManager {
    std::sync::Arc::default()
}

pub(crate) fn connect_sse(
    app: Option<AppHandle>,
    manager: SseManager,
    id: String,
    url: String,
    headers: Vec<crate::models::KeyValue>,
) -> Result<oneshot::Receiver<Result<(), SseError>>, SseError> {
    let mut connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    if connections.contains_key(&id) {
        return Err(SseError::AlreadyExists(id));
    }
    let identity = uuid::Uuid::new_v4();
    let state = SseConnectionState {
        id: id.clone(),
        url: url.clone(),
        status: "connecting".into(),
        error: None,
        event_count: 0,
    };
    emit_state(app.as_ref(), &state);
    let (ready, result) = oneshot::channel();
    let task = tokio::spawn({
        let id = id.clone();
        let manager = manager.clone();
        async move {
            let response = match open_stream(&url, &headers).await {
                Ok(response) => response,
                Err(error) => {
                    finish_connection(&manager, &id, identity, |mut state| {
                        state.status = "error".into();
                        state.error = Some(error.to_string());
                        emit_state(app.as_ref(), &state);
                    });
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            if with_current(&manager, &id, identity, |state| {
                state.status = "connected".into();
                emit_state(app.as_ref(), state);
            })
            .is_none()
            {
                return;
            }
            let _ = ready.send(Ok(()));
            let stream_error = read_events(response, |decoded| {
                with_current(&manager, &id, identity, |state| {
                    state.event_count += 1;
                    if let Some(app) = &app {
                        let event = SseEvent {
                            id: decoded
                                .id
                                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                            event_type: decoded.event_type,
                            data: decoded.data,
                            retry: decoded.retry,
                            timestamp: chrono::Utc::now().timestamp_millis() as u64,
                        };
                        let _ = app.emit(&format!("sse-{id}-event"), &event);
                    }
                });
            })
            .await
            .err()
            .map(|error| error.to_string());
            finish_connection(&manager, &id, identity, |mut state| {
                state.status = if stream_error.is_some() {
                    "error"
                } else {
                    "disconnected"
                }
                .into();
                state.error = stream_error;
                emit_state(app.as_ref(), &state);
            });
        }
    });
    connections.insert(
        id,
        SessionConnection {
            state,
            outbound: (),
            task,
            identity,
        },
    );
    Ok(result)
}

async fn open_stream(
    url: &str,
    headers: &[crate::models::KeyValue],
) -> Result<reqwest::Response, SseError> {
    let mut header_map = HeaderMap::new();
    header_map.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("text/event-stream"),
    );
    header_map.insert(
        reqwest::header::CACHE_CONTROL,
        reqwest::header::HeaderValue::from_static("no-cache"),
    );
    for h in headers {
        if h.enabled && !h.key.is_empty() {
            let name =
                reqwest::header::HeaderName::from_bytes(h.key.as_bytes()).map_err(|error| {
                    SseError::Sse(format!("Invalid header name '{}': {}", h.key, error))
                })?;
            let value = reqwest::header::HeaderValue::from_str(&h.value).map_err(|error| {
                SseError::Sse(format!("Invalid header value for '{}': {}", h.key, error))
            })?;
            header_map.append(name, value);
        }
    }
    let client = reqwest::Client::builder()
        .redirect(crate::http::redirect_policy(false))
        .referer(false)
        .danger_accept_invalid_certs(false)
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|error| SseError::Sse(error.to_string()))?;
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client.get(url).headers(header_map).send(),
    )
    .await
    .map_err(|_| SseError::Sse("SSE connection timed out after 30 seconds".into()))?
    .map_err(|error| SseError::Sse(error.to_string()))?;
    if !response.status().is_success() {
        return Err(SseError::Sse(format!(
            "SSE endpoint returned HTTP {}",
            response.status()
        )));
    }
    Ok(response)
}

async fn read_events(
    response: reqwest::Response,
    mut emit: impl FnMut(DecodedSseEvent),
) -> Result<(), SseError> {
    let mut stream = response.bytes_stream();
    let mut decoder = SseDecoder::default();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| SseError::Sse(error.to_string()))?;
        for event in decoder.push(&chunk)? {
            emit(event);
        }
    }
    for event in decoder.finish()? {
        emit(event);
    }
    Ok(())
}

fn emit_state(app: Option<&AppHandle>, state: &SseConnectionState) {
    if let Some(app) = app {
        let _ = app.emit(&format!("sse-{}-state", state.id), state);
    }
}

pub(crate) fn get_sse_state(
    manager: &SseManager,
    id: &str,
) -> Result<SseConnectionState, SseError> {
    let connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    connections
        .get(id)
        .map(|connection| connection.state.clone())
        .ok_or_else(|| SseError::NotFound(id.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_handles_fields_values_crlf_and_boundaries_split_across_chunks() {
        let mut decoder = SseDecoder::default();
        let chunks: &[&[u8]] = &[
            b"eve",
            b"nt: update\r\nid: 7\r",
            b"\ndata: first ",
            b"half\r\ndata: second\r\n\r",
            b"\n",
        ];
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(decoder.push(chunk).unwrap());
        }

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "update");
        assert_eq!(events[0].id.as_deref(), Some("7"));
        assert_eq!(events[0].data, "first half\nsecond");
    }

    #[test]
    fn decoder_emits_multiple_events_with_lf_and_cr_boundaries() {
        let mut decoder = SseDecoder::default();
        let mut events = decoder.push(b"data: one\n\ndata: two\r\rnext:").unwrap();
        events.extend(decoder.finish().unwrap());

        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "one");
        assert_eq!(events[1].data, "two");
    }

    #[test]
    fn decoder_preserves_utf8_for_terminated_final_event() {
        let mut decoder = SseDecoder::default();
        assert!(decoder.push(b"data: caf\xc3").unwrap().is_empty());
        let events = decoder.push(b"\xa9\n\n").unwrap();

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "caf\u{e9}");
        assert!(decoder.finish().unwrap().is_empty());
    }

    #[test]
    fn decoder_emits_final_event_terminated_by_trailing_cr_blank_line() {
        let mut decoder = SseDecoder::default();
        assert!(decoder.push(b"data: final\r\r").unwrap().is_empty());

        let events = decoder.finish().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "final");
    }

    #[test]
    fn decoder_discards_unterminated_final_event() {
        let mut decoder = SseDecoder::default();
        assert!(decoder.push(b"data: incomplete\n").unwrap().is_empty());
        assert!(decoder.finish().unwrap().is_empty());

        assert!(decoder.push(b"data: also incomplete").unwrap().is_empty());
        assert!(decoder.finish().unwrap().is_empty());
    }

    #[test]
    fn decoder_caps_total_event_even_when_each_line_fits() {
        let payload = "x".repeat(SseDecoder::MAX_EVENT_BYTES / 4);
        let line = format!("data: {payload}\n");
        let mut decoder = SseDecoder::default();
        for _ in 0..3 {
            assert!(decoder.push(line.as_bytes()).unwrap().is_empty());
        }
        assert!(decoder
            .push(line.as_bytes())
            .unwrap_err()
            .to_string()
            .contains("SSE event exceeds"));
    }

    #[test]
    fn decoder_resets_the_event_budget_after_dispatch() {
        let first = "x".repeat(SseDecoder::MAX_EVENT_BYTES / 2);
        let chunk = format!("data: {first}\n\n");
        let mut decoder = SseDecoder::default();
        for _ in 0..3 {
            assert_eq!(decoder.push(chunk.as_bytes()).unwrap()[0].data, first);
        }
    }

    #[test]
    fn decoder_rejects_oversized_unterminated_line() {
        let mut decoder = SseDecoder::default();
        let oversized = vec![b'x'; SseDecoder::MAX_BUFFER_BYTES + 1];
        let result = decoder.push(&oversized);
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("without a line break"));
    }
}
