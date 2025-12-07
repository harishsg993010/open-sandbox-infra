//! WebSocket API for real-time log streaming.

use crate::auth::AuthenticatedTenant;
use crate::db::{DbPool, JobRepo};
use crate::error::{AppError, AppResult};
use crate::scheduler::Scheduler;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    response::IntoResponse,
    Extension,
};
use futures_util::{SinkExt, StreamExt};
use sandbox_types::{ExecutionResult, JobId, JobStatus, LogStream, VmLogMessage};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::{debug, error, info, warn};

/// WebSocket state.
#[derive(Clone)]
pub struct WsState {
    pub db: Arc<DbPool>,
    pub scheduler: Arc<Scheduler>,
}

/// WebSocket message from server to client.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsServerMessage {
    /// Job status update.
    Status {
        job_id: String,
        status: JobStatus,
    },
    /// Log line from job.
    Log {
        job_id: String,
        stream: LogStream,
        data: String,
        timestamp: String,
    },
    /// Job completed with result.
    Completed {
        job_id: String,
        result: ExecutionResult,
    },
    /// Error message.
    Error { message: String },
    /// Ping (keepalive).
    Ping,
}

/// WebSocket message from client to server.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsClientMessage {
    /// Subscribe to job updates.
    Subscribe { job_id: String },
    /// Unsubscribe from job updates.
    Unsubscribe { job_id: String },
    /// Pong (response to ping).
    Pong,
}

/// WebSocket handler for job logs.
pub async fn job_logs_ws(
    ws: WebSocketUpgrade,
    State(state): State<WsState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Path(job_id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let job_id: JobId = job_id
        .parse()
        .map_err(|_| AppError::invalid_request("Invalid job ID"))?;

    // Verify job exists and belongs to tenant
    let job_repo = JobRepo::new(&state.db);
    let job = job_repo
        .find_by_id(&job_id)
        .await?
        .ok_or_else(|| AppError::not_found("Job not found"))?;

    if job.tenant_id != tenant.id.to_string() {
        return Err(AppError::forbidden("Job belongs to another tenant"));
    }

    info!("WebSocket connection for job {} logs", job_id);

    Ok(ws.on_upgrade(move |socket| handle_job_logs_socket(socket, state, job_id)))
}

/// Handle WebSocket connection for job logs.
async fn handle_job_logs_socket(socket: WebSocket, state: WsState, job_id: JobId) {
    let (mut sender, mut receiver) = socket.split();

    // Subscribe to job completions
    let mut completion_rx = state.scheduler.subscribe_completions();

    // Check if job is already completed
    let job_repo = JobRepo::new(&state.db);
    if let Ok(Some(job)) = job_repo.find_by_id(&job_id).await {
        let status = job.parse_status();

        // Send current status
        let status_msg = WsServerMessage::Status {
            job_id: job_id.to_string(),
            status: status.clone(),
        };

        if let Ok(json) = serde_json::to_string(&status_msg) {
            let _ = sender.send(Message::Text(json)).await;
        }

        // If already completed, send result and close
        if status.is_terminal() {
            if let Some(result) = job.to_execution_result() {
                let completed_msg = WsServerMessage::Completed {
                    job_id: job_id.to_string(),
                    result,
                };

                if let Ok(json) = serde_json::to_string(&completed_msg) {
                    let _ = sender.send(Message::Text(json)).await;
                }
            }

            let _ = sender.close().await;
            return;
        }
    }

    // Spawn task to listen for completions
    let job_id_clone = job_id.clone();
    let completion_task = tokio::spawn(async move {
        while let Ok((completed_id, result)) = completion_rx.recv().await {
            if completed_id == job_id_clone {
                return Some(result);
            }
        }
        None
    });

    // Spawn task to handle incoming messages
    let incoming_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = receiver.next().await {
            match msg {
                Message::Text(text) => {
                    if let Ok(client_msg) = serde_json::from_str::<WsClientMessage>(&text) {
                        debug!("Received client message: {:?}", client_msg);
                    }
                }
                Message::Ping(data) => {
                    // Pong is handled automatically by axum
                }
                Message::Close(_) => {
                    debug!("Client closed WebSocket");
                    break;
                }
                _ => {}
            }
        }
    });

    // Wait for either completion or client disconnect
    tokio::select! {
        result = completion_task => {
            if let Ok(Some(execution_result)) = result {
                let completed_msg = WsServerMessage::Completed {
                    job_id: job_id.to_string(),
                    result: execution_result,
                };

                if let Ok(json) = serde_json::to_string(&completed_msg) {
                    let _ = sender.send(Message::Text(json)).await;
                }
            }
        }
        _ = incoming_task => {
            debug!("Client disconnected");
        }
    }

    let _ = sender.close().await;
    debug!("WebSocket closed for job {}", job_id);
}

/// General WebSocket endpoint for subscribing to multiple jobs.
pub async fn jobs_ws(
    ws: WebSocketUpgrade,
    State(state): State<WsState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
) -> impl IntoResponse {
    info!("WebSocket connection for tenant {}", tenant.id);

    ws.on_upgrade(move |socket| handle_jobs_socket(socket, state, tenant))
}

/// Handle general WebSocket connection.
async fn handle_jobs_socket(socket: WebSocket, state: WsState, tenant: AuthenticatedTenant) {
    let (mut sender, mut receiver) = socket.split();

    // Track subscribed job IDs
    let mut subscribed_jobs: std::collections::HashSet<JobId> = std::collections::HashSet::new();

    // Subscribe to completions
    let mut completion_rx = state.scheduler.subscribe_completions();

    // Ping interval
    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(30));

    loop {
        tokio::select! {
            // Handle incoming messages
            msg = receiver.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(client_msg) = serde_json::from_str::<WsClientMessage>(&text) {
                            match client_msg {
                                WsClientMessage::Subscribe { job_id } => {
                                    if let Ok(jid) = job_id.parse::<JobId>() {
                                        // Verify job belongs to tenant
                                        let job_repo = JobRepo::new(&state.db);
                                        if let Ok(Some(job)) = job_repo.find_by_id(&jid).await {
                                            if job.tenant_id == tenant.id.to_string() {
                                                subscribed_jobs.insert(jid.clone());
                                                debug!("Subscribed to job {}", job_id);

                                                // Send current status
                                                let status_msg = WsServerMessage::Status {
                                                    job_id: job_id.clone(),
                                                    status: job.parse_status(),
                                                };
                                                if let Ok(json) = serde_json::to_string(&status_msg) {
                                                    let _ = sender.send(Message::Text(json)).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WsClientMessage::Unsubscribe { job_id } => {
                                    if let Ok(jid) = job_id.parse::<JobId>() {
                                        subscribed_jobs.remove(&jid);
                                        debug!("Unsubscribed from job {}", job_id);
                                    }
                                }
                                WsClientMessage::Pong => {}
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        debug!("Client disconnected");
                        break;
                    }
                    _ => {}
                }
            }

            // Handle job completions
            result = completion_rx.recv() => {
                if let Ok((job_id, execution_result)) = result {
                    if subscribed_jobs.contains(&job_id) {
                        let completed_msg = WsServerMessage::Completed {
                            job_id: job_id.to_string(),
                            result: execution_result,
                        };
                        if let Ok(json) = serde_json::to_string(&completed_msg) {
                            if sender.send(Message::Text(json)).await.is_err() {
                                break;
                            }
                        }
                        subscribed_jobs.remove(&job_id);
                    }
                }
            }

            // Send ping
            _ = ping_interval.tick() => {
                let ping_msg = WsServerMessage::Ping;
                if let Ok(json) = serde_json::to_string(&ping_msg) {
                    if sender.send(Message::Text(json)).await.is_err() {
                        break;
                    }
                }
            }
        }
    }

    let _ = sender.close().await;
    debug!("WebSocket closed for tenant {}", tenant.id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_server_message_serialization() {
        let msg = WsServerMessage::Status {
            job_id: "test-123".to_string(),
            status: JobStatus::Running,
        };

        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("\"type\":\"status\""));
        assert!(json.contains("running"));
    }

    #[test]
    fn test_client_message_deserialization() {
        let json = r#"{"type":"subscribe","job_id":"test-123"}"#;
        let msg: WsClientMessage = serde_json::from_str(json).unwrap();

        match msg {
            WsClientMessage::Subscribe { job_id } => {
                assert_eq!(job_id, "test-123");
            }
            _ => panic!("Wrong message type"),
        }
    }
}
