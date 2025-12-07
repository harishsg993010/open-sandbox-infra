//! HTTP API handlers.

use crate::auth::AuthenticatedTenant;
use crate::db::{DbPool, JobRepo, SandboxRepo};
use crate::error::{AppError, AppResult, ResultExt};
use crate::models::JobInfo;
use crate::scheduler::Scheduler;
use crate::vm_manager::VmManager;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Extension, Json,
};
use sandbox_types::{
    CreateSandboxRequest, ExecutionRequest, ExecutionResult, JobId, JobStatus, Language,
    ResourceLimits, SandboxId, SandboxMetadata, SubmitJobRequest, SubmitJobResponse,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracing::{debug, info};

/// Application state for HTTP handlers.
#[derive(Clone)]
pub struct AppState {
    pub db: Arc<DbPool>,
    pub vm_manager: Arc<VmManager>,
    pub scheduler: Arc<Scheduler>,
}

// ============================================================================
// Health Check
// ============================================================================

/// Health check response.
#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    pub active_sandboxes: usize,
}

/// Health check endpoint.
pub async fn health_check(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "healthy".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        active_sandboxes: state.vm_manager.active_sandbox_count(),
    })
}

// ============================================================================
// Sandbox Endpoints
// ============================================================================

/// Create a new sandbox.
pub async fn create_sandbox(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Json(request): Json<CreateSandboxRequest>,
) -> AppResult<(StatusCode, Json<SandboxMetadata>)> {
    info!("Creating sandbox for tenant {} (language: {})", tenant.id, request.language);

    // Check sandbox limit
    let sandbox_repo = SandboxRepo::new(&state.db);
    let sandbox_count = sandbox_repo.count_for_tenant(&tenant.id).await?;

    if sandbox_count >= tenant.max_sandboxes as i64 {
        return Err(AppError::rate_limited(format!(
            "Sandbox limit reached ({}/{})",
            sandbox_count, tenant.max_sandboxes
        )));
    }

    // Create sandbox
    let metadata = state
        .vm_manager
        .create_sandbox(
            tenant.id.clone(),
            request.language,
            request.resource_limits,
        )
        .await?;

    Ok((StatusCode::CREATED, Json(metadata)))
}

/// List sandboxes for the authenticated tenant.
pub async fn list_sandboxes(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
) -> AppResult<Json<Vec<SandboxMetadata>>> {
    debug!("Listing sandboxes for tenant {}", tenant.id);

    let sandboxes = state.vm_manager.list_sandboxes(&tenant.id).await?;

    Ok(Json(sandboxes))
}

/// Get a specific sandbox.
pub async fn get_sandbox(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Path(sandbox_id): Path<String>,
) -> AppResult<Json<SandboxMetadata>> {
    let sandbox_id: SandboxId = sandbox_id
        .parse()
        .map_err(|_| AppError::invalid_request("Invalid sandbox ID"))?;

    let sandbox = state
        .vm_manager
        .get_sandbox(&sandbox_id)
        .await?
        .or_not_found("Sandbox not found")?;

    // Verify ownership
    if sandbox.tenant_id != tenant.id {
        return Err(AppError::forbidden("Sandbox belongs to another tenant"));
    }

    Ok(Json(sandbox))
}

/// Delete a sandbox.
pub async fn delete_sandbox(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Path(sandbox_id): Path<String>,
) -> AppResult<StatusCode> {
    let sandbox_id: SandboxId = sandbox_id
        .parse()
        .map_err(|_| AppError::invalid_request("Invalid sandbox ID"))?;

    // Verify ownership
    let sandbox = state
        .vm_manager
        .get_sandbox(&sandbox_id)
        .await?
        .or_not_found("Sandbox not found")?;

    if sandbox.tenant_id != tenant.id {
        return Err(AppError::forbidden("Sandbox belongs to another tenant"));
    }

    info!("Deleting sandbox {} for tenant {}", sandbox_id, tenant.id);

    state.vm_manager.destroy_sandbox(&sandbox_id).await?;

    Ok(StatusCode::NO_CONTENT)
}

// ============================================================================
// Job Endpoints
// ============================================================================

/// Submit a new job.
pub async fn submit_job(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Json(request): Json<SubmitJobRequest>,
) -> AppResult<(StatusCode, Json<SubmitJobResponse>)> {
    info!(
        "Submitting job for tenant {} (language: {})",
        tenant.id, request.language
    );

    // Convert to ExecutionRequest
    let exec_request = ExecutionRequest {
        tenant_id: tenant.id.clone(),
        language: request.language,
        code: request.code,
        deps: request.deps,
        resource_limits: request.resource_limits,
        sandbox_id: request.sandbox_id,
    };

    // Submit to scheduler
    let (job_id, sandbox_id) = state.scheduler.submit_job(&tenant, exec_request).await?;

    Ok((
        StatusCode::ACCEPTED,
        Json(SubmitJobResponse {
            job_id,
            sandbox_id,
            status: JobStatus::Queued,
        }),
    ))
}

/// Get job status and result.
pub async fn get_job(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Path(job_id): Path<String>,
) -> AppResult<Json<JobInfo>> {
    let job_id: JobId = job_id
        .parse()
        .map_err(|_| AppError::invalid_request("Invalid job ID"))?;

    let job_row = state
        .scheduler
        .get_job(&job_id, &tenant.id)
        .await?
        .or_not_found("Job not found")?;

    Ok(Json(JobInfo::from(job_row)))
}

/// List jobs for the authenticated tenant.
pub async fn list_jobs(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
) -> AppResult<Json<Vec<JobInfo>>> {
    let job_repo = JobRepo::new(&state.db);
    let jobs = job_repo.list_for_tenant(&tenant.id, 100).await?;

    Ok(Json(jobs.into_iter().map(JobInfo::from).collect()))
}

/// Cancel a job.
pub async fn cancel_job(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Path(job_id): Path<String>,
) -> AppResult<StatusCode> {
    let job_id: JobId = job_id
        .parse()
        .map_err(|_| AppError::invalid_request("Invalid job ID"))?;

    state.scheduler.cancel_job(&job_id, &tenant.id).await?;

    Ok(StatusCode::NO_CONTENT)
}

// ============================================================================
// Execute Endpoint (synchronous execution)
// ============================================================================

/// Execute code synchronously and return the result.
pub async fn execute_code(
    State(state): State<AppState>,
    Extension(tenant): Extension<AuthenticatedTenant>,
    Json(request): Json<SubmitJobRequest>,
) -> AppResult<Json<ExecutionResult>> {
    info!(
        "Executing code synchronously for tenant {} (language: {})",
        tenant.id, request.language
    );

    // Convert to ExecutionRequest
    let exec_request = ExecutionRequest {
        tenant_id: tenant.id.clone(),
        language: request.language,
        code: request.code,
        deps: request.deps,
        resource_limits: request.resource_limits,
        sandbox_id: request.sandbox_id,
    };

    // Submit to scheduler
    let (job_id, sandbox_id) = state.scheduler.submit_job(&tenant, exec_request.clone()).await?;

    // Subscribe to completion
    let mut completion_rx = state.scheduler.subscribe_completions();

    // Wait for completion with timeout
    let timeout = exec_request
        .resource_limits
        .as_ref()
        .map(|l| l.timeout_ms)
        .unwrap_or(30_000);

    let result = tokio::time::timeout(
        std::time::Duration::from_millis(timeout + 5000), // Add buffer
        async {
            while let Ok((completed_id, result)) = completion_rx.recv().await {
                if completed_id == job_id {
                    return Ok(result);
                }
            }
            Err(AppError::internal("Completion channel closed"))
        },
    )
    .await;

    match result {
        Ok(Ok(execution_result)) => Ok(Json(execution_result)),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(AppError::timeout("Job execution timed out")),
    }
}

// ============================================================================
// Admin Endpoints
// ============================================================================

/// Admin stats response.
#[derive(Debug, Serialize)]
pub struct StatsResponse {
    pub active_sandboxes: usize,
    pub waiting_jobs: usize,
}

/// Get scheduler stats (admin).
pub async fn get_stats(State(state): State<AppState>) -> Json<StatsResponse> {
    let stats = state.scheduler.stats();

    Json(StatsResponse {
        active_sandboxes: stats.active_sandboxes,
        waiting_jobs: stats.waiting_jobs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_health_response_serialization() {
        let response = HealthResponse {
            status: "healthy".to_string(),
            version: "0.1.0".to_string(),
            active_sandboxes: 5,
        };

        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("healthy"));
        assert!(json.contains("0.1.0"));
        assert!(json.contains("5"));
    }
}
