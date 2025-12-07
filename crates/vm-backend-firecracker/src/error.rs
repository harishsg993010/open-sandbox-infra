//! Error types for the VM backend.

use std::path::PathBuf;
use thiserror::Error;

/// Result type for VM backend operations.
pub type VmResult<T> = Result<T, VmError>;

/// Errors that can occur during VM operations.
#[derive(Debug, Error)]
pub enum VmError {
    /// Failed to communicate with Firecracker's API.
    #[error("Firecracker API error: {0}")]
    FirecrackerApiError(String),

    /// Failed to spawn or manage Firecracker process.
    #[error("Process spawn error: {0}")]
    ProcessSpawnError(String),

    /// I/O error during file operations.
    #[error("I/O error: {source}")]
    IoError {
        #[from]
        source: std::io::Error,
    },

    /// VSOCK communication error.
    #[error("VSOCK error: {0}")]
    VsockError(String),

    /// Operation timed out.
    #[error("Operation timed out after {0}ms")]
    Timeout(u64),

    /// VM is not in the expected state.
    #[error("VM state error: expected {expected}, got {actual}")]
    StateError { expected: String, actual: String },

    /// Configuration error.
    #[error("Configuration error: {0}")]
    ConfigError(String),

    /// Required file not found.
    #[error("File not found: {0}")]
    FileNotFound(PathBuf),

    /// VM was killed or crashed unexpectedly.
    #[error("VM died unexpectedly (exit code: {exit_code:?})")]
    VmDied { exit_code: Option<i32> },

    /// Job execution failed.
    #[error("Job execution failed: {0}")]
    JobExecutionError(String),

    /// JSON serialization/deserialization error.
    #[error("JSON error: {0}")]
    JsonError(String),

    /// Guest agent not responding.
    #[error("Guest agent not responding")]
    AgentNotResponding,

    /// Invalid VSOCK CID.
    #[error("Invalid VSOCK CID: {0}")]
    InvalidVsockCid(u32),

    /// Firecracker binary not found or not executable.
    #[error("Firecracker binary error: {0}")]
    FirecrackerBinaryError(String),

    /// Platform not supported.
    #[error("Platform not supported: {0}")]
    PlatformNotSupported(String),

    /// Generic internal error.
    #[error("Internal error: {0}")]
    InternalError(String),
}

impl VmError {
    /// Create a new Firecracker API error.
    pub fn api_error(msg: impl Into<String>) -> Self {
        VmError::FirecrackerApiError(msg.into())
    }

    /// Create a new process spawn error.
    pub fn spawn_error(msg: impl Into<String>) -> Self {
        VmError::ProcessSpawnError(msg.into())
    }

    /// Create a new VSOCK error.
    pub fn vsock_error(msg: impl Into<String>) -> Self {
        VmError::VsockError(msg.into())
    }

    /// Create a new configuration error.
    pub fn config_error(msg: impl Into<String>) -> Self {
        VmError::ConfigError(msg.into())
    }

    /// Create a new state error.
    pub fn state_error(expected: impl Into<String>, actual: impl Into<String>) -> Self {
        VmError::StateError {
            expected: expected.into(),
            actual: actual.into(),
        }
    }

    /// Create a timeout error.
    pub fn timeout(ms: u64) -> Self {
        VmError::Timeout(ms)
    }

    /// Create a job execution error.
    pub fn job_error(msg: impl Into<String>) -> Self {
        VmError::JobExecutionError(msg.into())
    }

    /// Check if this error is retryable.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            VmError::Timeout(_)
                | VmError::AgentNotResponding
                | VmError::VsockError(_)
                | VmError::IoError { .. }
        )
    }

    /// Check if this error indicates the VM is dead.
    pub fn is_vm_dead(&self) -> bool {
        matches!(self, VmError::VmDied { .. } | VmError::AgentNotResponding)
    }
}

impl From<serde_json::Error> for VmError {
    fn from(e: serde_json::Error) -> Self {
        VmError::JsonError(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = VmError::Timeout(5000);
        assert!(err.to_string().contains("5000"));

        let err = VmError::api_error("connection refused");
        assert!(err.to_string().contains("connection refused"));
    }

    #[test]
    fn test_error_retryable() {
        assert!(VmError::Timeout(1000).is_retryable());
        assert!(VmError::AgentNotResponding.is_retryable());
        assert!(!VmError::ConfigError("bad config".to_string()).is_retryable());
    }

    #[test]
    fn test_error_vm_dead() {
        assert!(VmError::VmDied { exit_code: Some(1) }.is_vm_dead());
        assert!(VmError::AgentNotResponding.is_vm_dead());
        assert!(!VmError::Timeout(1000).is_vm_dead());
    }
}
