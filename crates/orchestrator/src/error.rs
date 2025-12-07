//! Application error types and HTTP error responses.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use sandbox_types::ApiError as ApiErrorPayload;
use sandbox_types::ErrorCode;
use std::fmt;
use thiserror::Error;

/// Application error type.
#[derive(Debug, Error)]
pub enum AppError {
    /// Invalid request (400).
    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    /// Authentication failed (401).
    #[error("Unauthorized: {0}")]
    Unauthorized(String),

    /// Access denied (403).
    #[error("Forbidden: {0}")]
    Forbidden(String),

    /// Resource not found (404).
    #[error("Not found: {0}")]
    NotFound(String),

    /// Conflict with existing resource (409).
    #[error("Conflict: {0}")]
    Conflict(String),

    /// Rate limit exceeded (429).
    #[error("Rate limited: {0}")]
    RateLimited(String),

    /// Internal server error (500).
    #[error("Internal error: {0}")]
    InternalError(String),

    /// Operation timed out (504).
    #[error("Timeout: {0}")]
    Timeout(String),

    /// Sandbox/VM error (500).
    #[error("Sandbox error: {0}")]
    SandboxError(String),

    /// Database error.
    #[error("Database error: {0}")]
    DatabaseError(#[from] sqlx::Error),

    /// VM backend error.
    #[error("VM error: {0}")]
    VmError(#[from] vm_backend_firecracker::VmError),

    /// JSON serialization error.
    #[error("JSON error: {0}")]
    JsonError(#[from] serde_json::Error),
}

impl AppError {
    /// Get the HTTP status code for this error.
    pub fn status_code(&self) -> StatusCode {
        match self {
            AppError::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            AppError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            AppError::Forbidden(_) => StatusCode::FORBIDDEN,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::RateLimited(_) => StatusCode::TOO_MANY_REQUESTS,
            AppError::InternalError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::Timeout(_) => StatusCode::GATEWAY_TIMEOUT,
            AppError::SandboxError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::DatabaseError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::VmError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::JsonError(_) => StatusCode::BAD_REQUEST,
        }
    }

    /// Get the error code for this error.
    pub fn error_code(&self) -> ErrorCode {
        match self {
            AppError::InvalidRequest(_) => ErrorCode::InvalidRequest,
            AppError::Unauthorized(_) => ErrorCode::Unauthorized,
            AppError::Forbidden(_) => ErrorCode::Forbidden,
            AppError::NotFound(_) => ErrorCode::NotFound,
            AppError::Conflict(_) => ErrorCode::Conflict,
            AppError::RateLimited(_) => ErrorCode::RateLimited,
            AppError::InternalError(_) => ErrorCode::InternalError,
            AppError::Timeout(_) => ErrorCode::Timeout,
            AppError::SandboxError(_) => ErrorCode::SandboxError,
            AppError::DatabaseError(_) => ErrorCode::InternalError,
            AppError::VmError(_) => ErrorCode::SandboxError,
            AppError::JsonError(_) => ErrorCode::InvalidRequest,
        }
    }

    /// Create an invalid request error.
    pub fn invalid_request(msg: impl Into<String>) -> Self {
        AppError::InvalidRequest(msg.into())
    }

    /// Create an unauthorized error.
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        AppError::Unauthorized(msg.into())
    }

    /// Create a forbidden error.
    pub fn forbidden(msg: impl Into<String>) -> Self {
        AppError::Forbidden(msg.into())
    }

    /// Create a not found error.
    pub fn not_found(msg: impl Into<String>) -> Self {
        AppError::NotFound(msg.into())
    }

    /// Create a conflict error.
    pub fn conflict(msg: impl Into<String>) -> Self {
        AppError::Conflict(msg.into())
    }

    /// Create a rate limited error.
    pub fn rate_limited(msg: impl Into<String>) -> Self {
        AppError::RateLimited(msg.into())
    }

    /// Create an internal error.
    pub fn internal(msg: impl Into<String>) -> Self {
        AppError::InternalError(msg.into())
    }

    /// Create a timeout error.
    pub fn timeout(msg: impl Into<String>) -> Self {
        AppError::Timeout(msg.into())
    }

    /// Create a sandbox error.
    pub fn sandbox_error(msg: impl Into<String>) -> Self {
        AppError::SandboxError(msg.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        let error_code = self.error_code();
        let message = self.to_string();

        // Log the error
        if status.is_server_error() {
            tracing::error!("Server error: {}", message);
        } else if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            tracing::warn!("Auth error: {}", message);
        } else {
            tracing::debug!("Client error: {}", message);
        }

        let body = ApiErrorPayload::new(error_code, message);
        (status, Json(body)).into_response()
    }
}

/// Result type for application operations.
pub type AppResult<T> = Result<T, AppError>;

/// Extension trait for converting errors with context.
pub trait ResultExt<T> {
    /// Convert an error with context message.
    fn with_context(self, msg: impl Into<String>) -> AppResult<T>;

    /// Convert to a not found error if the option is None.
    fn or_not_found(self, msg: impl Into<String>) -> AppResult<T>;
}

impl<T, E: fmt::Display> ResultExt<T> for Result<T, E> {
    fn with_context(self, msg: impl Into<String>) -> AppResult<T> {
        self.map_err(|e| AppError::internal(format!("{}: {}", msg.into(), e)))
    }

    fn or_not_found(self, msg: impl Into<String>) -> AppResult<T> {
        self.map_err(|_| AppError::not_found(msg))
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn with_context(self, msg: impl Into<String>) -> AppResult<T> {
        self.ok_or_else(|| AppError::internal(msg.into()))
    }

    fn or_not_found(self, msg: impl Into<String>) -> AppResult<T> {
        self.ok_or_else(|| AppError::not_found(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_status_codes() {
        assert_eq!(
            AppError::InvalidRequest("test".to_string()).status_code(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            AppError::Unauthorized("test".to_string()).status_code(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            AppError::NotFound("test".to_string()).status_code(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            AppError::InternalError("test".to_string()).status_code(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn test_error_codes() {
        assert_eq!(
            AppError::InvalidRequest("test".to_string()).error_code(),
            ErrorCode::InvalidRequest
        );
        assert_eq!(
            AppError::SandboxError("test".to_string()).error_code(),
            ErrorCode::SandboxError
        );
    }

    #[test]
    fn test_result_ext_option() {
        let some: Option<i32> = Some(42);
        let none: Option<i32> = None;

        assert_eq!(some.or_not_found("not found").unwrap(), 42);
        assert!(none.or_not_found("not found").is_err());
    }
}
