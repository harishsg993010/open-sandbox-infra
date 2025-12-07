//! Database models and domain types.

use chrono::{DateTime, Utc};
use sandbox_types::{
    ExecutionResult, JobId, JobStatus, Language, ResourceLimits, SandboxId, SandboxMetadata,
    SandboxState, TenantId,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Tenant database model.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct TenantRow {
    pub id: String,
    pub name: String,
    pub api_key_hash: String,
    pub created_at: DateTime<Utc>,
    pub max_sandboxes: i32,
    pub max_concurrency: i32,
    pub rate_limit: i32,
    pub is_active: bool,
}

impl TenantRow {
    /// Convert to TenantId.
    pub fn tenant_id(&self) -> TenantId {
        TenantId::from_uuid(Uuid::parse_str(&self.id).unwrap_or_default())
    }
}

/// Create tenant request.
#[derive(Debug, Clone)]
pub struct CreateTenant {
    pub name: String,
    pub api_key_hash: String,
    pub max_sandboxes: u32,
    pub max_concurrency: u32,
    pub rate_limit: u32,
}

/// Sandbox database model.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct SandboxRow {
    pub id: String,
    pub tenant_id: String,
    pub state: String,
    pub language: String,
    pub vm_pid: Option<i32>,
    pub vsock_cid: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_job_at: Option<DateTime<Utc>>,
    pub resource_limits: String, // JSON
}

impl SandboxRow {
    /// Convert to SandboxId.
    pub fn sandbox_id(&self) -> SandboxId {
        SandboxId::from_uuid(Uuid::parse_str(&self.id).unwrap_or_default())
    }

    /// Convert to TenantId.
    pub fn tenant_id(&self) -> TenantId {
        TenantId::from_uuid(Uuid::parse_str(&self.tenant_id).unwrap_or_default())
    }

    /// Parse the state.
    pub fn parse_state(&self) -> SandboxState {
        self.state.parse().unwrap_or(SandboxState::Failed)
    }

    /// Parse the language.
    pub fn parse_language(&self) -> Language {
        match self.language.as_str() {
            "python" => Language::Python,
            "node" => Language::Node,
            "shell" => Language::Shell,
            other => Language::Custom(other.to_string()),
        }
    }

    /// Parse resource limits from JSON.
    pub fn parse_resource_limits(&self) -> ResourceLimits {
        serde_json::from_str(&self.resource_limits).unwrap_or_default()
    }

    /// Convert to SandboxMetadata.
    pub fn to_metadata(&self) -> SandboxMetadata {
        SandboxMetadata {
            sandbox_id: self.sandbox_id(),
            tenant_id: self.tenant_id(),
            state: self.parse_state(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            last_job_at: self.last_job_at,
            vm_pid: self.vm_pid.map(|p| p as u32),
            resource_limits: self.parse_resource_limits(),
            language: self.parse_language(),
        }
    }
}

/// Create sandbox request.
#[derive(Debug, Clone)]
pub struct CreateSandbox {
    pub sandbox_id: SandboxId,
    pub tenant_id: TenantId,
    pub language: Language,
    pub resource_limits: ResourceLimits,
}

/// Update sandbox request.
#[derive(Debug, Clone, Default)]
pub struct UpdateSandbox {
    pub state: Option<SandboxState>,
    pub vm_pid: Option<Option<u32>>,
    pub vsock_cid: Option<Option<u32>>,
    pub last_job_at: Option<DateTime<Utc>>,
}

impl UpdateSandbox {
    pub fn state(state: SandboxState) -> Self {
        Self {
            state: Some(state),
            ..Default::default()
        }
    }

    pub fn with_vm_info(state: SandboxState, vm_pid: u32, vsock_cid: u32) -> Self {
        Self {
            state: Some(state),
            vm_pid: Some(Some(vm_pid)),
            vsock_cid: Some(Some(vsock_cid)),
            ..Default::default()
        }
    }

    pub fn stopped() -> Self {
        Self {
            state: Some(SandboxState::Stopped),
            vm_pid: Some(None),
            vsock_cid: Some(None),
            ..Default::default()
        }
    }
}

/// Job database model.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct JobRow {
    pub id: String,
    pub sandbox_id: String,
    pub tenant_id: String,
    pub status: String,
    pub language: String,
    pub code: String,
    pub deps: String,  // JSON array
    pub resource_limits: String, // JSON
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub exit_code: Option<i32>,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
    pub duration_ms: Option<i64>,
}

impl JobRow {
    /// Convert to JobId.
    pub fn job_id(&self) -> JobId {
        JobId::from_uuid(Uuid::parse_str(&self.id).unwrap_or_default())
    }

    /// Convert to SandboxId.
    pub fn sandbox_id(&self) -> SandboxId {
        SandboxId::from_uuid(Uuid::parse_str(&self.sandbox_id).unwrap_or_default())
    }

    /// Convert to TenantId.
    pub fn tenant_id(&self) -> TenantId {
        TenantId::from_uuid(Uuid::parse_str(&self.tenant_id).unwrap_or_default())
    }

    /// Parse the status.
    pub fn parse_status(&self) -> JobStatus {
        self.status.parse().unwrap_or(JobStatus::Failed)
    }

    /// Parse the language.
    pub fn parse_language(&self) -> Language {
        match self.language.as_str() {
            "python" => Language::Python,
            "node" => Language::Node,
            "shell" => Language::Shell,
            other => Language::Custom(other.to_string()),
        }
    }

    /// Parse dependencies from JSON.
    pub fn parse_deps(&self) -> Vec<String> {
        serde_json::from_str(&self.deps).unwrap_or_default()
    }

    /// Parse resource limits from JSON.
    pub fn parse_resource_limits(&self) -> ResourceLimits {
        serde_json::from_str(&self.resource_limits).unwrap_or_default()
    }

    /// Convert to ExecutionResult if finished.
    pub fn to_execution_result(&self) -> Option<ExecutionResult> {
        if !self.parse_status().is_terminal() {
            return None;
        }

        Some(ExecutionResult {
            job_id: self.job_id(),
            exit_code: self.exit_code.unwrap_or(-1),
            stdout: self.stdout.clone().unwrap_or_default(),
            stderr: self.stderr.clone().unwrap_or_default(),
            duration_ms: self.duration_ms.unwrap_or(0) as u64,
            succeeded: self.exit_code == Some(0),
            timestamp: self.finished_at.unwrap_or_else(Utc::now),
        })
    }
}

/// Create job request.
#[derive(Debug, Clone)]
pub struct CreateJob {
    pub job_id: JobId,
    pub sandbox_id: SandboxId,
    pub tenant_id: TenantId,
    pub language: Language,
    pub code: String,
    pub deps: Vec<String>,
    pub resource_limits: ResourceLimits,
}

/// Update job request.
#[derive(Debug, Clone, Default)]
pub struct UpdateJob {
    pub status: Option<JobStatus>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub exit_code: Option<i32>,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
    pub duration_ms: Option<u64>,
}

impl UpdateJob {
    pub fn started() -> Self {
        Self {
            status: Some(JobStatus::Running),
            started_at: Some(Utc::now()),
            ..Default::default()
        }
    }

    pub fn completed(result: &ExecutionResult) -> Self {
        Self {
            status: Some(if result.succeeded {
                JobStatus::Completed
            } else {
                JobStatus::Failed
            }),
            started_at: None,
            finished_at: Some(Utc::now()),
            exit_code: Some(result.exit_code),
            stdout: Some(result.stdout.clone()),
            stderr: Some(result.stderr.clone()),
            duration_ms: Some(result.duration_ms),
        }
    }

    pub fn failed(error: &str) -> Self {
        Self {
            status: Some(JobStatus::Failed),
            finished_at: Some(Utc::now()),
            exit_code: Some(-1),
            stderr: Some(error.to_string()),
            ..Default::default()
        }
    }

    pub fn cancelled() -> Self {
        Self {
            status: Some(JobStatus::Cancelled),
            finished_at: Some(Utc::now()),
            ..Default::default()
        }
    }
}

/// Job with full information for API responses.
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

impl From<JobRow> for JobInfo {
    fn from(row: JobRow) -> Self {
        Self {
            job_id: row.job_id(),
            sandbox_id: row.sandbox_id(),
            tenant_id: row.tenant_id(),
            status: row.parse_status(),
            language: row.parse_language(),
            created_at: row.created_at,
            started_at: row.started_at,
            finished_at: row.finished_at,
            result: row.to_execution_result(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sandbox_row_conversion() {
        let row = SandboxRow {
            id: Uuid::new_v4().to_string(),
            tenant_id: Uuid::new_v4().to_string(),
            state: "ready".to_string(),
            language: "python".to_string(),
            vm_pid: Some(12345),
            vsock_cid: Some(3),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_job_at: None,
            resource_limits: r#"{"memory_mb":128,"cpu_cores":1.0,"timeout_ms":30000}"#.to_string(),
        };

        let metadata = row.to_metadata();
        assert_eq!(metadata.state, SandboxState::Ready);
        assert_eq!(metadata.vm_pid, Some(12345));
        assert_eq!(metadata.resource_limits.memory_mb, 128);
    }

    #[test]
    fn test_job_row_conversion() {
        let row = JobRow {
            id: Uuid::new_v4().to_string(),
            sandbox_id: Uuid::new_v4().to_string(),
            tenant_id: Uuid::new_v4().to_string(),
            status: "completed".to_string(),
            language: "python".to_string(),
            code: "print('hello')".to_string(),
            deps: "[]".to_string(),
            resource_limits: "{}".to_string(),
            created_at: Utc::now(),
            started_at: Some(Utc::now()),
            finished_at: Some(Utc::now()),
            exit_code: Some(0),
            stdout: Some("hello\n".to_string()),
            stderr: Some(String::new()),
            duration_ms: Some(100),
        };

        let result = row.to_execution_result().unwrap();
        assert!(result.succeeded);
        assert_eq!(result.exit_code, 0);
        assert_eq!(result.stdout, "hello\n");
    }

    #[test]
    fn test_update_job_from_result() {
        let result = ExecutionResult::new(
            JobId::new(),
            0,
            "output".to_string(),
            String::new(),
            500,
        );

        let update = UpdateJob::completed(&result);
        assert_eq!(update.status, Some(JobStatus::Completed));
        assert_eq!(update.exit_code, Some(0));
        assert!(update.duration_ms.is_some());
    }
}
