//! Shared types for the sandbox orchestrator system.
//!
//! This crate defines all the common types used across the orchestrator,
//! VM backend, and communication protocols.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

// ============================================================================
// Newtype IDs
// ============================================================================

/// Unique identifier for a sandbox (Firecracker micro-VM instance).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SandboxId(pub Uuid);

impl SandboxId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }

    pub fn to_string(&self) -> String {
        self.0.to_string()
    }
}

impl Default for SandboxId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for SandboxId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::str::FromStr for SandboxId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

/// Unique identifier for a job execution.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(pub Uuid);

impl JobId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }

    pub fn to_string(&self) -> String {
        self.0.to_string()
    }
}

impl Default for JobId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::str::FromStr for JobId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

/// Unique identifier for a tenant (customer/user).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TenantId(pub Uuid);

impl TenantId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }

    pub fn to_string(&self) -> String {
        self.0.to_string()
    }
}

impl Default for TenantId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::str::FromStr for TenantId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

/// Unique identifier for an API key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ApiKeyId(pub Uuid);

impl ApiKeyId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }

    pub fn to_string(&self) -> String {
        self.0.to_string()
    }
}

impl Default for ApiKeyId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for ApiKeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

// ============================================================================
// Language Support
// ============================================================================

/// Supported programming languages for code execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Python,
    Node,
    Shell,
    #[serde(rename = "custom")]
    Custom(String),
}

impl Language {
    pub fn as_str(&self) -> &str {
        match self {
            Language::Python => "python",
            Language::Node => "node",
            Language::Shell => "shell",
            Language::Custom(s) => s.as_str(),
        }
    }
}

impl Default for Language {
    fn default() -> Self {
        Language::Python
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Language::Python => write!(f, "python"),
            Language::Node => write!(f, "node"),
            Language::Shell => write!(f, "shell"),
            Language::Custom(s) => write!(f, "custom:{}", s),
        }
    }
}

// ============================================================================
// Resource Limits
// ============================================================================

/// Resource limits for sandbox execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceLimits {
    /// Memory limit in megabytes.
    pub memory_mb: u32,
    /// CPU cores (can be fractional, e.g., 0.5 for half a core).
    pub cpu_cores: f32,
    /// Execution timeout in milliseconds.
    pub timeout_ms: u64,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            memory_mb: 128,
            cpu_cores: 1.0,
            timeout_ms: 30_000, // 30 seconds
        }
    }
}

impl ResourceLimits {
    pub fn new(memory_mb: u32, cpu_cores: f32, timeout_ms: u64) -> Self {
        Self {
            memory_mb,
            cpu_cores,
            timeout_ms,
        }
    }

    /// Create resource limits with only timeout specified.
    pub fn with_timeout(timeout_ms: u64) -> Self {
        Self {
            timeout_ms,
            ..Default::default()
        }
    }

    /// Create resource limits with memory and CPU specified.
    pub fn with_resources(memory_mb: u32, cpu_cores: f32) -> Self {
        Self {
            memory_mb,
            cpu_cores,
            ..Default::default()
        }
    }
}

// ============================================================================
// Execution Request/Result
// ============================================================================

/// Request to execute code in a sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionRequest {
    /// Tenant making the request.
    pub tenant_id: TenantId,
    /// Programming language to use.
    pub language: Language,
    /// Code to execute.
    pub code: String,
    /// Dependencies to install (e.g., pip packages).
    #[serde(default)]
    pub deps: Vec<String>,
    /// Resource limits for this execution.
    #[serde(default)]
    pub resource_limits: Option<ResourceLimits>,
    /// Optional sandbox ID for reusing an existing sandbox.
    #[serde(default)]
    pub sandbox_id: Option<SandboxId>,
}

impl ExecutionRequest {
    pub fn new(tenant_id: TenantId, language: Language, code: String) -> Self {
        Self {
            tenant_id,
            language,
            code,
            deps: Vec::new(),
            resource_limits: None,
            sandbox_id: None,
        }
    }

    pub fn with_deps(mut self, deps: Vec<String>) -> Self {
        self.deps = deps;
        self
    }

    pub fn with_limits(mut self, limits: ResourceLimits) -> Self {
        self.resource_limits = Some(limits);
        self
    }

    pub fn with_sandbox(mut self, sandbox_id: SandboxId) -> Self {
        self.sandbox_id = Some(sandbox_id);
        self
    }

    /// Get effective resource limits (defaults if not specified).
    pub fn effective_limits(&self) -> ResourceLimits {
        self.resource_limits.clone().unwrap_or_default()
    }
}

/// Result of code execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    /// Job ID for this execution.
    pub job_id: JobId,
    /// Exit code from the process.
    pub exit_code: i32,
    /// Standard output.
    pub stdout: String,
    /// Standard error.
    pub stderr: String,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
    /// Whether execution succeeded (exit_code == 0 and no timeout).
    pub succeeded: bool,
    /// Timestamp when execution completed.
    pub timestamp: DateTime<Utc>,
}

impl ExecutionResult {
    pub fn new(
        job_id: JobId,
        exit_code: i32,
        stdout: String,
        stderr: String,
        duration_ms: u64,
    ) -> Self {
        Self {
            job_id,
            succeeded: exit_code == 0,
            exit_code,
            stdout,
            stderr,
            duration_ms,
            timestamp: Utc::now(),
        }
    }

    /// Create a timeout result.
    pub fn timeout(job_id: JobId, duration_ms: u64, partial_stdout: String, partial_stderr: String) -> Self {
        Self {
            job_id,
            exit_code: -999, // Special timeout exit code
            stdout: partial_stdout,
            stderr: partial_stderr,
            duration_ms,
            succeeded: false,
            timestamp: Utc::now(),
        }
    }

    /// Create an error result.
    pub fn error(job_id: JobId, error_message: String) -> Self {
        Self {
            job_id,
            exit_code: -1,
            stdout: String::new(),
            stderr: error_message,
            duration_ms: 0,
            succeeded: false,
            timestamp: Utc::now(),
        }
    }

    pub fn is_timeout(&self) -> bool {
        self.exit_code == -999
    }
}

// ============================================================================
// Sandbox State
// ============================================================================

/// Current state of a sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxState {
    /// Sandbox is being created (VM starting).
    Creating,
    /// Sandbox is ready to accept jobs.
    Ready,
    /// Sandbox is currently executing a job.
    Busy,
    /// Sandbox has been stopped.
    Stopped,
    /// Sandbox encountered an error.
    Failed,
}

impl SandboxState {
    pub fn as_str(&self) -> &str {
        match self {
            SandboxState::Creating => "creating",
            SandboxState::Ready => "ready",
            SandboxState::Busy => "busy",
            SandboxState::Stopped => "stopped",
            SandboxState::Failed => "failed",
        }
    }

    pub fn is_available(&self) -> bool {
        matches!(self, SandboxState::Ready)
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, SandboxState::Stopped | SandboxState::Failed)
    }
}

impl Default for SandboxState {
    fn default() -> Self {
        SandboxState::Creating
    }
}

impl fmt::Display for SandboxState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::str::FromStr for SandboxState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "creating" => Ok(SandboxState::Creating),
            "ready" => Ok(SandboxState::Ready),
            "busy" => Ok(SandboxState::Busy),
            "stopped" => Ok(SandboxState::Stopped),
            "failed" => Ok(SandboxState::Failed),
            _ => Err(format!("Unknown sandbox state: {}", s)),
        }
    }
}

// ============================================================================
// Sandbox Metadata
// ============================================================================

/// Metadata about a sandbox instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxMetadata {
    /// Unique sandbox identifier.
    pub sandbox_id: SandboxId,
    /// Tenant that owns this sandbox.
    pub tenant_id: TenantId,
    /// Current state.
    pub state: SandboxState,
    /// When the sandbox was created.
    pub created_at: DateTime<Utc>,
    /// When the sandbox was last updated.
    pub updated_at: DateTime<Utc>,
    /// When the sandbox last ran a job.
    pub last_job_at: Option<DateTime<Utc>>,
    /// Process ID of the VM (if running).
    pub vm_pid: Option<u32>,
    /// Resource limits for this sandbox.
    pub resource_limits: ResourceLimits,
    /// Language this sandbox supports.
    pub language: Language,
}

impl SandboxMetadata {
    pub fn new(tenant_id: TenantId, language: Language, resource_limits: ResourceLimits) -> Self {
        let now = Utc::now();
        Self {
            sandbox_id: SandboxId::new(),
            tenant_id,
            state: SandboxState::Creating,
            created_at: now,
            updated_at: now,
            last_job_at: None,
            vm_pid: None,
            resource_limits,
            language,
        }
    }

    pub fn with_sandbox_id(mut self, sandbox_id: SandboxId) -> Self {
        self.sandbox_id = sandbox_id;
        self
    }

    pub fn is_available(&self) -> bool {
        self.state.is_available()
    }
}

// ============================================================================
// Job Status
// ============================================================================

/// Status of a job in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    /// Job is waiting in the queue.
    Queued,
    /// Job is currently running.
    Running,
    /// Job completed successfully.
    Completed,
    /// Job failed.
    Failed,
    /// Job was cancelled.
    Cancelled,
}

impl JobStatus {
    pub fn as_str(&self) -> &str {
        match self {
            JobStatus::Queued => "queued",
            JobStatus::Running => "running",
            JobStatus::Completed => "completed",
            JobStatus::Failed => "failed",
            JobStatus::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, JobStatus::Completed | JobStatus::Failed | JobStatus::Cancelled)
    }
}

impl Default for JobStatus {
    fn default() -> Self {
        JobStatus::Queued
    }
}

impl fmt::Display for JobStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::str::FromStr for JobStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "queued" => Ok(JobStatus::Queued),
            "running" => Ok(JobStatus::Running),
            "completed" => Ok(JobStatus::Completed),
            "failed" => Ok(JobStatus::Failed),
            "cancelled" => Ok(JobStatus::Cancelled),
            _ => Err(format!("Unknown job status: {}", s)),
        }
    }
}

// ============================================================================
// VM Communication Protocol
// ============================================================================

/// Job request sent to the VM agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmJobRequest {
    pub job_id: JobId,
    pub language: Language,
    pub code: String,
    pub deps: Vec<String>,
    pub limits: ResourceLimits,
}

impl VmJobRequest {
    pub fn from_execution_request(job_id: JobId, req: &ExecutionRequest) -> Self {
        Self {
            job_id,
            language: req.language.clone(),
            code: req.code.clone(),
            deps: req.deps.clone(),
            limits: req.effective_limits(),
        }
    }
}

/// Job result returned from the VM agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmJobResult {
    pub job_id: JobId,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

impl VmJobResult {
    pub fn into_execution_result(self) -> ExecutionResult {
        ExecutionResult::new(
            self.job_id,
            self.exit_code,
            self.stdout,
            self.stderr,
            self.duration_ms,
        )
    }
}

/// Log message from the VM agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmLogMessage {
    pub job_id: JobId,
    pub stream: LogStream,
    pub data: String,
    pub timestamp: DateTime<Utc>,
}

/// Log stream type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}

// ============================================================================
// API Types
// ============================================================================

/// Request to create a new sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSandboxRequest {
    pub language: Language,
    #[serde(default)]
    pub resource_limits: Option<ResourceLimits>,
}

/// Request to submit a job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitJobRequest {
    pub language: Language,
    pub code: String,
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default)]
    pub resource_limits: Option<ResourceLimits>,
    #[serde(default)]
    pub sandbox_id: Option<SandboxId>,
}

/// Response after submitting a job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitJobResponse {
    pub job_id: JobId,
    pub sandbox_id: SandboxId,
    pub status: JobStatus,
}

/// Job information response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobInfo {
    pub job_id: JobId,
    pub sandbox_id: SandboxId,
    pub tenant_id: TenantId,
    pub status: JobStatus,
    pub language: Language,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub result: Option<ExecutionResult>,
}

// ============================================================================
// Tenant Types
// ============================================================================

/// Tenant information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tenant {
    pub id: TenantId,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub max_sandboxes: u32,
    pub max_concurrency: u32,
}

impl Tenant {
    pub fn new(name: String) -> Self {
        Self {
            id: TenantId::new(),
            name,
            created_at: Utc::now(),
            max_sandboxes: 10,
            max_concurrency: 5,
        }
    }
}

// ============================================================================
// Error Types
// ============================================================================

/// Common error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    InvalidRequest,
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    RateLimited,
    InternalError,
    Timeout,
    SandboxError,
}

impl ErrorCode {
    pub fn http_status(&self) -> u16 {
        match self {
            ErrorCode::InvalidRequest => 400,
            ErrorCode::Unauthorized => 401,
            ErrorCode::Forbidden => 403,
            ErrorCode::NotFound => 404,
            ErrorCode::Conflict => 409,
            ErrorCode::RateLimited => 429,
            ErrorCode::InternalError => 500,
            ErrorCode::Timeout => 504,
            ErrorCode::SandboxError => 500,
        }
    }
}

/// API error response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sandbox_id_serialization() {
        let id = SandboxId::new();
        let json = serde_json::to_string(&id).unwrap();
        let parsed: SandboxId = serde_json::from_str(&json).unwrap();
        assert_eq!(id, parsed);
    }

    #[test]
    fn test_language_serialization() {
        let lang = Language::Python;
        let json = serde_json::to_string(&lang).unwrap();
        assert_eq!(json, "\"python\"");

        let parsed: Language = serde_json::from_str(&json).unwrap();
        assert_eq!(lang, parsed);
    }

    #[test]
    fn test_resource_limits_default() {
        let limits = ResourceLimits::default();
        assert_eq!(limits.memory_mb, 128);
        assert_eq!(limits.cpu_cores, 1.0);
        assert_eq!(limits.timeout_ms, 30_000);
    }

    #[test]
    fn test_execution_result_timeout() {
        let job_id = JobId::new();
        let result = ExecutionResult::timeout(
            job_id.clone(),
            5000,
            "partial output".to_string(),
            "".to_string(),
        );
        assert!(result.is_timeout());
        assert!(!result.succeeded);
        assert_eq!(result.exit_code, -999);
    }

    #[test]
    fn test_sandbox_state_parsing() {
        assert_eq!("ready".parse::<SandboxState>().unwrap(), SandboxState::Ready);
        assert_eq!("READY".parse::<SandboxState>().unwrap(), SandboxState::Ready);
        assert!("invalid".parse::<SandboxState>().is_err());
    }

    #[test]
    fn test_job_status_terminal() {
        assert!(!JobStatus::Queued.is_terminal());
        assert!(!JobStatus::Running.is_terminal());
        assert!(JobStatus::Completed.is_terminal());
        assert!(JobStatus::Failed.is_terminal());
        assert!(JobStatus::Cancelled.is_terminal());
    }

    #[test]
    fn test_execution_request_builder() {
        let tenant_id = TenantId::new();
        let req = ExecutionRequest::new(
            tenant_id.clone(),
            Language::Python,
            "print('hello')".to_string(),
        )
        .with_deps(vec!["requests".to_string()])
        .with_limits(ResourceLimits::new(256, 2.0, 60_000));

        assert_eq!(req.tenant_id, tenant_id);
        assert_eq!(req.deps.len(), 1);
        assert_eq!(req.effective_limits().memory_mb, 256);
    }
}
