//! VSOCK communication for host-guest messaging.
//!
//! This module provides VSOCK communication between the host and guest VMs.
//! On Linux, it uses the tokio-vsock crate for real VSOCK support.
//! On other platforms, it provides stub implementations that return errors.

use crate::error::{VmError, VmResult};
use sandbox_types::{VmJobRequest, VmJobResult};
use std::path::Path;
use std::time::Duration;
use tracing::{debug, warn};

#[cfg(unix)]
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// Default port for the guest agent.
pub const AGENT_PORT: u32 = 5000;

/// Message types for the VSOCK protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageType {
    JobRequest,
    JobResult,
    Ping,
    Pong,
    Error,
}

impl MessageType {
    pub fn as_byte(&self) -> u8 {
        match self {
            MessageType::JobRequest => 1,
            MessageType::JobResult => 2,
            MessageType::Ping => 3,
            MessageType::Pong => 4,
            MessageType::Error => 255,
        }
    }

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(MessageType::JobRequest),
            2 => Some(MessageType::JobResult),
            3 => Some(MessageType::Ping),
            4 => Some(MessageType::Pong),
            255 => Some(MessageType::Error),
            _ => None,
        }
    }
}

/// Frame format for VSOCK messages:
/// - 1 byte: message type
/// - 4 bytes: payload length (big-endian)
/// - N bytes: JSON payload
pub struct VsockFrame {
    pub msg_type: MessageType,
    pub payload: Vec<u8>,
}

impl VsockFrame {
    pub fn new(msg_type: MessageType, payload: Vec<u8>) -> Self {
        Self { msg_type, payload }
    }

    pub fn job_request(job: &VmJobRequest) -> VmResult<Self> {
        let payload = serde_json::to_vec(job)?;
        Ok(Self::new(MessageType::JobRequest, payload))
    }

    pub fn ping() -> Self {
        Self::new(MessageType::Ping, vec![])
    }

    pub fn encode(&self) -> Vec<u8> {
        let len = self.payload.len() as u32;
        let mut buf = Vec::with_capacity(5 + self.payload.len());
        buf.push(self.msg_type.as_byte());
        buf.extend_from_slice(&len.to_be_bytes());
        buf.extend_from_slice(&self.payload);
        buf
    }
}

/// VSOCK client for communicating with the guest agent.
#[derive(Debug)]
pub struct VsockClient {
    vsock_cid: u32,
    uds_path: String,
}

impl VsockClient {
    /// Create a new VSOCK client.
    pub fn new(vsock_cid: u32, uds_path: impl AsRef<Path>) -> Self {
        Self {
            vsock_cid,
            uds_path: uds_path.as_ref().to_string_lossy().to_string(),
        }
    }

    // ========================================================================
    // NOTE: Native VSOCK implementations removed - Firecracker uses UDS proxy
    // The tokio-vsock direct connection doesn't work with Firecracker's vsock
    // backend. All Unix platforms now use the UDS proxy approach below.
    // ========================================================================

    // ========================================================================
    // Unix implementations using UDS proxy (works with Firecracker)
    // Note: Firecracker uses UDS proxy for VSOCK, not native VSOCK
    // ========================================================================

    #[cfg(unix)]
    pub async fn send_job(&self, job: &VmJobRequest) -> VmResult<()> {
        self.send_job_via_uds(job).await
    }

    #[cfg(unix)]
    pub async fn wait_for_result(&self, timeout: Duration) -> VmResult<VmJobResult> {
        self.wait_for_result_via_uds(timeout).await
    }

    #[cfg(unix)]
    pub async fn ping(&self, timeout: Duration) -> VmResult<()> {
        self.ping_via_uds(timeout).await
    }

    #[cfg(unix)]
    pub async fn execute_job(
        &self,
        job: &VmJobRequest,
        timeout: Duration,
    ) -> VmResult<VmJobResult> {
        self.execute_job_via_uds(job, timeout).await
    }

    // ========================================================================
    // Non-Unix (Windows) stub implementations
    // ========================================================================

    #[cfg(not(unix))]
    pub async fn send_job(&self, _job: &VmJobRequest) -> VmResult<()> {
        Err(VmError::PlatformNotSupported(
            "VSOCK is not supported on this platform".to_string(),
        ))
    }

    #[cfg(not(unix))]
    pub async fn wait_for_result(&self, _timeout: Duration) -> VmResult<VmJobResult> {
        Err(VmError::PlatformNotSupported(
            "VSOCK is not supported on this platform".to_string(),
        ))
    }

    #[cfg(not(unix))]
    pub async fn ping(&self, _timeout: Duration) -> VmResult<()> {
        Err(VmError::PlatformNotSupported(
            "VSOCK is not supported on this platform".to_string(),
        ))
    }

    #[cfg(not(unix))]
    pub async fn execute_job(
        &self,
        _job: &VmJobRequest,
        _timeout: Duration,
    ) -> VmResult<VmJobResult> {
        Err(VmError::PlatformNotSupported(
            "VSOCK is not supported on this platform".to_string(),
        ))
    }

    // ========================================================================
    // UDS proxy implementations (for Unix)
    // ========================================================================

    /// Send job via UDS proxy (Firecracker's vsock-backend).
    #[cfg(unix)]
    pub async fn send_job_via_uds(&self, job: &VmJobRequest) -> VmResult<()> {
        debug!(
            "Connecting to guest agent via UDS proxy: {}",
            self.uds_path
        );

        let mut stream = tokio::net::UnixStream::connect(&self.uds_path)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to connect to UDS: {}", e)))?;

        // Send connection header for vsock-backend
        // Format: "CONNECT <port>\n"
        let connect_msg = format!("CONNECT {}\n", AGENT_PORT);
        stream.write_all(connect_msg.as_bytes()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send connect: {}", e))
        })?;

        // Wait for OK response from Firecracker vsock proxy
        let mut ok_buf = vec![0u8; 32];
        let n = stream.read(&mut ok_buf).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to read OK: {}", e))
        })?;
        let ok_response = String::from_utf8_lossy(&ok_buf[..n]);
        if !ok_response.starts_with("OK ") {
            return Err(VmError::vsock_error(format!("Expected OK, got: {}", ok_response)));
        }

        // Send job frame
        let frame = VsockFrame::job_request(job)?;
        stream.write_all(&frame.encode()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send job via UDS: {}", e))
        })?;

        stream.flush().await.map_err(|e| {
            VmError::vsock_error(format!("Failed to flush UDS: {}", e))
        })?;

        debug!("Job {} sent via UDS proxy", job.job_id);
        Ok(())
    }

    /// Wait for result via UDS proxy.
    #[cfg(unix)]
    pub async fn wait_for_result_via_uds(&self, timeout: Duration) -> VmResult<VmJobResult> {
        let stream = tokio::net::UnixStream::connect(&self.uds_path)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to connect to UDS: {}", e)))?;

        let result = tokio::time::timeout(timeout, Self::read_result_from_uds(stream)).await;

        match result {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(VmError::timeout(timeout.as_millis() as u64)),
        }
    }

    #[cfg(unix)]
    async fn read_result_from_uds(
        mut stream: tokio::net::UnixStream,
    ) -> VmResult<VmJobResult> {
        // Read frame header
        let mut header = [0u8; 5];
        stream
            .read_exact(&mut header)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to read header: {}", e)))?;

        let msg_type = MessageType::from_byte(header[0])
            .ok_or_else(|| VmError::vsock_error("Invalid message type"))?;

        let len = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;

        if msg_type == MessageType::Error {
            let mut payload = vec![0u8; len];
            stream.read_exact(&mut payload).await.map_err(|e| {
                VmError::vsock_error(format!("Failed to read error: {}", e))
            })?;
            let error_msg = String::from_utf8_lossy(&payload);
            return Err(VmError::job_error(error_msg.to_string()));
        }

        if msg_type != MessageType::JobResult {
            return Err(VmError::vsock_error(format!(
                "Expected JobResult, got {:?}",
                msg_type
            )));
        }

        let mut payload = vec![0u8; len];
        stream
            .read_exact(&mut payload)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to read payload: {}", e)))?;

        let result: VmJobResult = serde_json::from_slice(&payload)?;
        Ok(result)
    }

    /// Ping via UDS proxy.
    #[cfg(unix)]
    pub async fn ping_via_uds(&self, timeout: Duration) -> VmResult<()> {
        debug!("Connecting to UDS: {}", self.uds_path);

        let mut stream = tokio::net::UnixStream::connect(&self.uds_path)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to connect to UDS {}: {}", self.uds_path, e)))?;

        // Send connect header
        let connect_msg = format!("CONNECT {}\n", AGENT_PORT);
        debug!("Sending: {:?}", connect_msg);
        stream.write_all(connect_msg.as_bytes()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send connect: {}", e))
        })?;
        stream.flush().await.map_err(|e| {
            VmError::vsock_error(format!("Failed to flush after connect: {}", e))
        })?;

        // Wait for OK response from Firecracker vsock proxy
        // Use a longer timeout and readable check
        let mut ok_buf = vec![0u8; 64];

        // Try to read with timeout
        let read_result = tokio::time::timeout(
            Duration::from_secs(2),
            stream.read(&mut ok_buf)
        ).await;

        let n = match read_result {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return Err(VmError::vsock_error(format!("Failed to read OK: {}", e))),
            Err(_) => return Err(VmError::vsock_error("Timeout waiting for OK response".to_string())),
        };

        // len=0 means the connection was closed without a response - agent isn't listening yet
        if n == 0 {
            return Err(VmError::vsock_error("Connection closed (agent not ready)".to_string()));
        }

        let ok_response = String::from_utf8_lossy(&ok_buf[..n]);
        debug!("VSOCK proxy response: {:?} (bytes: {:?})", ok_response, &ok_buf[..n]);
        if !ok_response.starts_with("OK ") {
            return Err(VmError::vsock_error(format!("Expected OK, got: {} (len={})", ok_response.trim(), n)));
        }

        // Send ping
        let frame = VsockFrame::ping();
        stream.write_all(&frame.encode()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send ping: {}", e))
        })?;
        stream.flush().await.map_err(|e| {
            VmError::vsock_error(format!("Failed to flush: {}", e))
        })?;

        // Wait for pong
        let result = tokio::time::timeout(timeout, async {
            let mut header = [0u8; 5];
            stream.read_exact(&mut header).await.map_err(|e| {
                VmError::vsock_error(format!("Failed to read pong: {}", e))
            })?;

            let msg_type = MessageType::from_byte(header[0]);
            if msg_type != Some(MessageType::Pong) {
                return Err(VmError::vsock_error("Expected pong"));
            }
            Ok(())
        })
        .await;

        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(VmError::AgentNotResponding),
        }
    }

    /// Execute job via UDS proxy.
    #[cfg(unix)]
    pub async fn execute_job_via_uds(
        &self,
        job: &VmJobRequest,
        timeout: Duration,
    ) -> VmResult<VmJobResult> {
        use tracing::error;

        debug!(
            "Executing job {} via UDS proxy (timeout: {:?})",
            job.job_id, timeout
        );

        let mut stream = tokio::net::UnixStream::connect(&self.uds_path)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to connect: {}", e)))?;

        // Send connect header
        let connect_msg = format!("CONNECT {}\n", AGENT_PORT);
        stream.write_all(connect_msg.as_bytes()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send connect: {}", e))
        })?;

        // Wait for OK response from Firecracker vsock proxy
        let mut ok_buf = vec![0u8; 32];
        let n = stream.read(&mut ok_buf).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to read OK: {}", e))
        })?;
        let ok_response = String::from_utf8_lossy(&ok_buf[..n]);
        if !ok_response.starts_with("OK ") {
            return Err(VmError::vsock_error(format!("Expected OK, got: {}", ok_response)));
        }

        // Send job
        let frame = VsockFrame::job_request(job)?;
        stream.write_all(&frame.encode()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send job: {}", e))
        })?;
        stream.flush().await.map_err(|e| {
            VmError::vsock_error(format!("Failed to flush: {}", e))
        })?;

        // Wait for result
        let result = tokio::time::timeout(timeout, Self::read_result_from_uds(stream)).await;

        match result {
            Ok(Ok(result)) => {
                debug!("Job {} completed", job.job_id);
                Ok(result)
            }
            Ok(Err(e)) => {
                error!("Job {} failed: {}", job.job_id, e);
                Err(e)
            }
            Err(_) => {
                warn!("Job {} timed out", job.job_id);
                Err(VmError::timeout(timeout.as_millis() as u64))
            }
        }
    }
}

/// Stream logs from a job execution (line-based streaming).
#[cfg(unix)]
pub struct LogStreamer {
    reader: BufReader<tokio::net::UnixStream>,
}

#[cfg(unix)]
impl LogStreamer {
    /// Create a new log streamer connected to the guest.
    pub async fn connect(uds_path: &str, port: u32) -> VmResult<Self> {
        use tokio::io::AsyncWriteExt;

        let mut stream = tokio::net::UnixStream::connect(uds_path)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to connect: {}", e)))?;

        // Send connect header for log streaming
        let connect_msg = format!("CONNECT {}\n", port);
        stream.write_all(connect_msg.as_bytes()).await.map_err(|e| {
            VmError::vsock_error(format!("Failed to send connect: {}", e))
        })?;

        Ok(Self {
            reader: BufReader::new(stream),
        })
    }

    /// Read the next log line.
    pub async fn next_line(&mut self) -> VmResult<Option<String>> {
        let mut line = String::new();
        let bytes_read = self
            .reader
            .read_line(&mut line)
            .await
            .map_err(|e| VmError::vsock_error(format!("Failed to read log: {}", e)))?;

        if bytes_read == 0 {
            return Ok(None);
        }

        Ok(Some(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_message_type_roundtrip() {
        for msg_type in [
            MessageType::JobRequest,
            MessageType::JobResult,
            MessageType::Ping,
            MessageType::Pong,
            MessageType::Error,
        ] {
            let byte = msg_type.as_byte();
            let parsed = MessageType::from_byte(byte);
            assert_eq!(parsed, Some(msg_type));
        }
    }

    #[test]
    fn test_frame_encoding() {
        let frame = VsockFrame::new(MessageType::Ping, vec![]);
        let encoded = frame.encode();
        assert_eq!(encoded.len(), 5); // 1 byte type + 4 bytes length + 0 bytes payload
        assert_eq!(encoded[0], MessageType::Ping.as_byte());
        assert_eq!(&encoded[1..5], &[0, 0, 0, 0]); // Length = 0

        let frame = VsockFrame::new(MessageType::JobResult, vec![1, 2, 3, 4]);
        let encoded = frame.encode();
        assert_eq!(encoded.len(), 9); // 1 + 4 + 4
        assert_eq!(&encoded[1..5], &[0, 0, 0, 4]); // Length = 4
        assert_eq!(&encoded[5..], &[1, 2, 3, 4]);
    }

    #[test]
    fn test_job_request_frame() {
        use sandbox_types::{JobId, Language, ResourceLimits};

        let job = VmJobRequest {
            job_id: JobId::new(),
            language: Language::Python,
            code: "print('hello')".to_string(),
            deps: vec![],
            limits: ResourceLimits::default(),
        };

        let frame = VsockFrame::job_request(&job).unwrap();
        assert_eq!(frame.msg_type, MessageType::JobRequest);
        assert!(!frame.payload.is_empty());

        // Verify payload is valid JSON
        let _: VmJobRequest = serde_json::from_slice(&frame.payload).unwrap();
    }
}
