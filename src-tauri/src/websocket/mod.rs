use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};
use thiserror::Error;
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(Debug, Error)]
pub enum WsError {
    #[error("WebSocket error: {0}")]
    Ws(String),
    #[error("Connection not found: {0}")]
    NotFound(String),
    #[error("Connection already exists: {0}")]
    AlreadyExists(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsMessage {
    pub id: String,
    pub direction: String, // "sent" | "received"
    pub content: String,
    pub message_type: String, // "text" | "binary" | "ping" | "pong" | "close"
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsConnectionState {
    pub id: String,
    pub url: String,
    pub status: String, // "connecting" | "connected" | "disconnected" | "error"
    pub error: Option<String>,
    pub messages: Vec<WsMessage>,
}

pub(crate) struct SessionConnection<S, T> {
    pub(crate) state: S,
    pub(crate) outbound: T,
    pub(crate) task: tokio::task::JoinHandle<()>,
    pub(crate) identity: uuid::Uuid,
}

pub(crate) type Connections<S, T> =
    Arc<Mutex<std::collections::HashMap<String, SessionConnection<S, T>>>>;

pub(crate) fn with_current<S, T, R>(
    manager: &Connections<S, T>,
    id: &str,
    identity: uuid::Uuid,
    operation: impl FnOnce(&mut S) -> R,
) -> Option<R> {
    let mut connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    connections
        .get_mut(id)
        .filter(|connection| connection.identity == identity)
        .map(|connection| operation(&mut connection.state))
}

pub(crate) fn finish_connection<S, T>(
    manager: &Connections<S, T>,
    id: &str,
    identity: uuid::Uuid,
    operation: impl FnOnce(S),
) {
    let mut connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    if connections
        .get(id)
        .is_some_and(|connection| connection.identity == identity)
    {
        if let Some(connection) = connections.remove(id) {
            operation(connection.state);
        }
    }
}

pub(crate) async fn stop_connections<S, T>(manager: &Connections<S, T>, id: Option<&str>) {
    let tasks = {
        let mut connections = manager.lock().unwrap_or_else(|e| e.into_inner());
        let tasks: Vec<_> = match id {
            Some(id) => connections
                .remove(id)
                .into_iter()
                .map(|connection| connection.task)
                .collect(),
            None => connections
                .drain()
                .map(|(_, connection)| connection.task)
                .collect(),
        };
        for task in &tasks {
            task.abort();
        }
        tasks
    };
    for task in tasks {
        let _ = task.await;
    }
}

pub(crate) type WsManager = Connections<WsConnectionState, tokio::sync::mpsc::Sender<String>>;

const WS_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const WS_OUTBOUND_CAPACITY: usize = 256;

pub(crate) fn create_ws_manager() -> WsManager {
    Arc::default()
}

pub(crate) fn connect_websocket(
    app: Option<AppHandle>,
    manager: WsManager,
    id: String,
    url: String,
) -> Result<tokio::sync::oneshot::Receiver<Result<(), WsError>>, WsError> {
    let mut connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    if connections.contains_key(&id) {
        return Err(WsError::AlreadyExists(id));
    }
    let identity = uuid::Uuid::new_v4();
    let state = WsConnectionState {
        id: id.clone(),
        url: url.clone(),
        status: "connecting".into(),
        error: None,
        messages: vec![],
    };
    emit_state(app.as_ref(), &state);
    let (ready, result) = tokio::sync::oneshot::channel();
    let (outbound, mut incoming) = tokio::sync::mpsc::channel::<String>(WS_OUTBOUND_CAPACITY);
    let task = tokio::spawn({
        let manager = manager.clone();
        let id = id.clone();
        async move {
            let socket = tokio::time::timeout(WS_CONNECT_TIMEOUT, connect_async(&url)).await;
            let socket = match socket {
                Ok(Ok((socket, _))) => Ok(socket),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err(format!(
                    "Connection timed out after {} seconds",
                    WS_CONNECT_TIMEOUT.as_secs()
                )),
            };
            let socket = match socket {
                Ok(socket) => socket,
                Err(error) => {
                    finish_connection(&manager, &id, identity, |mut state| {
                        state.status = "error".into();
                        state.error = Some(error.clone());
                        emit_state(app.as_ref(), &state);
                    });
                    let _ = ready.send(Err(WsError::Ws(error)));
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
            let (mut write, mut read) = socket.split();
            let outgoing = async {
                while let Some(text) = incoming.recv().await {
                    write
                        .send(Message::Text(text.clone()))
                        .await
                        .map_err(|error| error.to_string())?;
                    record_message(app.as_ref(), &manager, &id, identity, "sent", text, "text");
                }
                Ok::<_, String>(())
            };
            let incoming = async {
                while let Some(message) = read.next().await {
                    let message = message.map_err(|error| error.to_string())?;
                    let (content, kind) = match &message {
                        Message::Text(text) => (text.to_string(), "text"),
                        Message::Binary(bytes) => {
                            (format!("[binary: {} bytes]", bytes.len()), "binary")
                        }
                        Message::Ping(_) => ("[ping]".into(), "ping"),
                        Message::Pong(_) => ("[pong]".into(), "pong"),
                        Message::Close(_) => ("[closed]".into(), "close"),
                        _ => continue,
                    };
                    record_message(
                        app.as_ref(),
                        &manager,
                        &id,
                        identity,
                        "received",
                        content,
                        kind,
                    );
                    if message.is_close() {
                        break;
                    }
                }
                Ok::<_, String>(())
            };
            let result = tokio::select! {
                result = outgoing => result,
                result = incoming => result,
            };
            drop(write);
            drop(read);
            finish_connection(&manager, &id, identity, |mut state| {
                state.status = if result.is_err() {
                    "error"
                } else {
                    "disconnected"
                }
                .into();
                state.error = result.err();
                emit_state(app.as_ref(), &state);
            });
        }
    });
    connections.insert(
        id,
        SessionConnection {
            state,
            outbound,
            task,
            identity,
        },
    );
    Ok(result)
}

fn emit_state(app: Option<&AppHandle>, state: &WsConnectionState) {
    if let Some(app) = app {
        let _ = app.emit(&format!("ws-{}-state", state.id), state);
    }
}

fn record_message(
    app: Option<&AppHandle>,
    manager: &WsManager,
    id: &str,
    identity: uuid::Uuid,
    direction: &str,
    content: String,
    kind: &str,
) {
    with_current(manager, id, identity, |state| {
        let message = WsMessage {
            id: uuid::Uuid::new_v4().to_string(),
            direction: direction.into(),
            content,
            message_type: kind.into(),
            timestamp: chrono::Utc::now().timestamp_millis() as u64,
        };
        if let Some(app) = app {
            let _ = app.emit(&format!("ws-{id}-message"), &message);
        }
        state.messages.push(message);
        const MAX_MESSAGES: usize = 500;
        if state.messages.len() > MAX_MESSAGES {
            state.messages.drain(..state.messages.len() - MAX_MESSAGES);
        }
    });
}

pub(crate) fn send_websocket_message(
    manager: &WsManager,
    id: &str,
    message: String,
) -> Result<(), WsError> {
    let connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    let connection = connections
        .get(id)
        .ok_or_else(|| WsError::NotFound(id.into()))?;
    if connection.state.status != "connected" {
        return Err(WsError::Ws("Connection is not ready".into()));
    }
    connection
        .outbound
        .try_send(message)
        .map_err(|error| match error {
            tokio::sync::mpsc::error::TrySendError::Full(_) => WsError::Ws(
                "Outbound message buffer is full; the peer is not consuming messages".into(),
            ),
            tokio::sync::mpsc::error::TrySendError::Closed(_) => {
                WsError::Ws("Connection is closed".into())
            }
        })
}

pub(crate) fn get_websocket_state(
    manager: &WsManager,
    id: &str,
) -> Result<WsConnectionState, WsError> {
    let connections = manager.lock().unwrap_or_else(|e| e.into_inner());
    connections
        .get(id)
        .map(|connection| connection.state.clone())
        .ok_or_else(|| WsError::NotFound(id.into()))
}
