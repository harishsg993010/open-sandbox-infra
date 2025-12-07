//! Scheduler for sandbox allocation and job queuing.

use crate::auth::AuthenticatedTenant;
use crate::db::{DbPool, JobRepo, SandboxRepo};
use crate::error::{AppError, AppResult};
use crate::models::{CreateJob, JobRow, UpdateJob};
use crate::vm_manager::VmManager;
use chrono::Utc;
use dashmap::DashMap;
use parking_lot::RwLock;
use sandbox_types::{
    ExecutionRequest, ExecutionResult, JobId, JobStatus, Language, ResourceLimits, SandboxId,
    SandboxMetadata, SandboxState, TenantId,
};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{debug, error, info, warn};

/// Job queue entry.
#[derive(Debug)]
pub struct QueuedJob {
    pub job_id: JobId,
    pub tenant_id: TenantId,
    pub sandbox_id: SandboxId,
    pub language: Language,
    pub code: String,
    pub deps: Vec<String>,
    pub limits: ResourceLimits,
    pub result_tx: oneshot::Sender<ExecutionResult>,
}

/// Scheduler manages sandbox allocation and job queuing.
pub struct Scheduler {
    /// Database pool.
    db: Arc<DbPool>,

    /// VM manager for sandbox lifecycle.
    vm_manager: Arc<VmManager>,

    /// Job queue sender.
    job_tx: mpsc::Sender<QueuedJob>,

    /// Per-tenant waiting queues (for jobs waiting for a sandbox).
    waiting_queues: DashMap<TenantId, VecDeque<QueuedJob>>,

    /// Broadcast channel for job completion notifications.
    completion_tx: broadcast::Sender<(JobId, ExecutionResult)>,

    /// Configuration.
    config: SchedulerConfig,
}

/// Scheduler configuration.
#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    /// Maximum sandboxes per tenant.
    pub max_sandboxes_per_tenant: u32,

    /// Maximum concurrent jobs per tenant.
    pub max_concurrency_per_tenant: u32,

    /// Default resource limits.
    pub default_limits: ResourceLimits,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            max_sandboxes_per_tenant: 10,
            max_concurrency_per_tenant: 5,
            default_limits: ResourceLimits::default(),
        }
    }
}

impl Scheduler {
    /// Create a new scheduler.
    pub fn new(
        db: Arc<DbPool>,
        vm_manager: Arc<VmManager>,
        config: SchedulerConfig,
    ) -> (Self, mpsc::Receiver<QueuedJob>) {
        let (job_tx, job_rx) = mpsc::channel(1000);
        let (completion_tx, _) = broadcast::channel(1000);

        let scheduler = Self {
            db,
            vm_manager,
            job_tx,
            waiting_queues: DashMap::new(),
            completion_tx,
            config,
        };

        (scheduler, job_rx)
    }

    /// Subscribe to job completion notifications.
    pub fn subscribe_completions(&self) -> broadcast::Receiver<(JobId, ExecutionResult)> {
        self.completion_tx.subscribe()
    }

    /// Submit a job for execution.
    pub async fn submit_job(
        &self,
        tenant: &AuthenticatedTenant,
        request: ExecutionRequest,
    ) -> AppResult<(JobId, SandboxId)> {
        let job_id = JobId::new();
        let limits = request.resource_limits.clone().unwrap_or_else(|| self.config.default_limits.clone());

        info!(
            "Submitting job {} for tenant {} (language: {})",
            job_id, tenant.id, request.language
        );

        // Check concurrency limit
        let job_repo = JobRepo::new(&self.db);
        let running_count = job_repo.count_running_for_tenant(&tenant.id).await?;

        if running_count >= tenant.max_concurrency as i64 {
            return Err(AppError::rate_limited(format!(
                "Concurrency limit reached ({}/{})",
                running_count, tenant.max_concurrency
            )));
        }

        // Get or create sandbox
        let sandbox_id = match request.sandbox_id {
            Some(id) => {
                // Verify sandbox exists and belongs to tenant
                let sandbox = self
                    .vm_manager
                    .get_sandbox(&id)
                    .await?
                    .ok_or_else(|| AppError::not_found("Sandbox not found"))?;

                if sandbox.tenant_id != tenant.id {
                    return Err(AppError::forbidden("Sandbox belongs to another tenant"));
                }

                if sandbox.state != SandboxState::Ready {
                    return Err(AppError::conflict(format!(
                        "Sandbox is not ready (state: {})",
                        sandbox.state
                    )));
                }

                id
            }
            None => {
                // Try to find an available sandbox or create one
                self.allocate_sandbox(tenant, &request.language, &limits)
                    .await?
            }
        };

        // Create job record
        let job_row = job_repo
            .create(CreateJob {
                job_id: job_id.clone(),
                sandbox_id: sandbox_id.clone(),
                tenant_id: tenant.id.clone(),
                language: request.language.clone(),
                code: request.code.clone(),
                deps: request.deps.clone(),
                resource_limits: limits.clone(),
            })
            .await?;

        // Create result channel
        let (result_tx, result_rx) = oneshot::channel();

        // Create queued job
        let queued_job = QueuedJob {
            job_id: job_id.clone(),
            tenant_id: tenant.id.clone(),
            sandbox_id: sandbox_id.clone(),
            language: request.language,
            code: request.code,
            deps: request.deps,
            limits,
            result_tx,
        };

        // Send to job queue
        self.job_tx
            .send(queued_job)
            .await
            .map_err(|_| AppError::internal("Job queue full"))?;

        debug!("Job {} queued for sandbox {}", job_id, sandbox_id);

        Ok((job_id, sandbox_id))
    }

    /// Allocate a sandbox for a job.
    async fn allocate_sandbox(
        &self,
        tenant: &AuthenticatedTenant,
        language: &Language,
        limits: &ResourceLimits,
    ) -> AppResult<SandboxId> {
        let sandbox_repo = SandboxRepo::new(&self.db);

        // Try to find an available sandbox
        let available = sandbox_repo
            .list_available(&tenant.id, language)
            .await?;

        if let Some(sandbox) = available.first() {
            debug!(
                "Reusing existing sandbox {} for tenant {}",
                sandbox.id, tenant.id
            );
            return Ok(sandbox.sandbox_id());
        }

        // Check if we can create a new sandbox
        let sandbox_count = sandbox_repo.count_for_tenant(&tenant.id).await?;

        if sandbox_count >= tenant.max_sandboxes as i64 {
            return Err(AppError::rate_limited(format!(
                "Sandbox limit reached ({}/{})",
                sandbox_count, tenant.max_sandboxes
            )));
        }

        // Create a new sandbox
        info!(
            "Creating new sandbox for tenant {} (language: {})",
            tenant.id, language
        );

        let metadata = self
            .vm_manager
            .create_sandbox(tenant.id.clone(), language.clone(), Some(limits.clone()))
            .await?;

        Ok(metadata.sandbox_id)
    }

    /// Get job status and result.
    pub async fn get_job(&self, job_id: &JobId, tenant_id: &TenantId) -> AppResult<Option<JobRow>> {
        let job_repo = JobRepo::new(&self.db);
        let job = job_repo.find_by_id(job_id).await?;

        // Verify tenant ownership
        if let Some(ref job) = job {
            if job.tenant_id != tenant_id.to_string() {
                return Err(AppError::forbidden("Job belongs to another tenant"));
            }
        }

        Ok(job)
    }

    /// Cancel a job.
    pub async fn cancel_job(&self, job_id: &JobId, tenant_id: &TenantId) -> AppResult<()> {
        let job_repo = JobRepo::new(&self.db);

        // Find and verify job
        let job = job_repo
            .find_by_id(job_id)
            .await?
            .ok_or_else(|| AppError::not_found("Job not found"))?;

        if job.tenant_id != tenant_id.to_string() {
            return Err(AppError::forbidden("Job belongs to another tenant"));
        }

        let status = job.parse_status();
        if status.is_terminal() {
            return Err(AppError::conflict("Job already completed"));
        }

        // Mark as cancelled
        job_repo.update(job_id, UpdateJob::cancelled()).await?;

        info!("Job {} cancelled", job_id);
        Ok(())
    }

    /// Process a completed job.
    pub fn notify_completion(&self, job_id: JobId, result: ExecutionResult) {
        // Broadcast completion (ignore send errors - no receivers is OK)
        let _ = self.completion_tx.send((job_id, result));
    }

    /// Get scheduler statistics.
    pub fn stats(&self) -> SchedulerStats {
        let waiting_jobs: usize = self
            .waiting_queues
            .iter()
            .map(|entry| entry.value().len())
            .sum();

        SchedulerStats {
            active_sandboxes: self.vm_manager.active_sandbox_count(),
            waiting_jobs,
        }
    }
}

/// Scheduler statistics.
#[derive(Debug, Clone)]
pub struct SchedulerStats {
    pub active_sandboxes: usize,
    pub waiting_jobs: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{init_pool, run_migrations, TenantRepo};
    use crate::config::{DatabaseConfig, PathsConfig};
    use crate::models::CreateTenant;
    use std::path::PathBuf;
    use vm_backend_firecracker::MockVmBackend;

    async fn setup_test_scheduler() -> (Scheduler, mpsc::Receiver<QueuedJob>, AuthenticatedTenant) {
        let config = DatabaseConfig {
            url: "sqlite::memory:".to_string(),
            max_connections: 1,
            min_connections: 1,
            connect_timeout_secs: 5,
            run_migrations: true,
        };

        let pool = Arc::new(init_pool(&config).await.unwrap());
        run_migrations(&pool).await.unwrap();

        // Create test tenant
        let tenant_repo = TenantRepo::new(&pool);
        let tenant_row = tenant_repo
            .create(CreateTenant {
                name: "Test".to_string(),
                api_key_hash: "hash".to_string(),
                max_sandboxes: 10,
                max_concurrency: 5,
                rate_limit: 100,
            })
            .await
            .unwrap();

        let tenant = AuthenticatedTenant {
            id: tenant_row.tenant_id(),
            name: tenant_row.name,
            max_sandboxes: tenant_row.max_sandboxes as u32,
            max_concurrency: tenant_row.max_concurrency as u32,
            rate_limit: tenant_row.rate_limit as u32,
        };

        let paths = PathsConfig {
            firecracker_binary: PathBuf::from("/usr/bin/firecracker"),
            jailer_binary: None,
            kernel_image: PathBuf::from("/tmp/vmlinux"),
            rootfs_image: PathBuf::from("/tmp/rootfs.ext4"),
            vm_state_base_dir: PathBuf::from("/tmp/sandbox-vms"),
        };

        let backend = Arc::new(MockVmBackend::default());
        let limits = ResourceLimits::default();
        let vm_manager = Arc::new(VmManager::with_backend(
            backend,
            pool.clone(),
            paths,
            limits.clone(),
        ));

        let scheduler_config = SchedulerConfig {
            max_sandboxes_per_tenant: 10,
            max_concurrency_per_tenant: 5,
            default_limits: limits,
        };

        let (scheduler, job_rx) = Scheduler::new(pool, vm_manager, scheduler_config);

        (scheduler, job_rx, tenant)
    }

    #[tokio::test]
    async fn test_submit_job() {
        let (scheduler, mut job_rx, tenant) = setup_test_scheduler().await;

        let request = ExecutionRequest::new(
            tenant.id.clone(),
            Language::Python,
            "print('hello')".to_string(),
        );

        let (job_id, sandbox_id) = scheduler.submit_job(&tenant, request).await.unwrap();

        // Job should be in queue
        let queued = job_rx.try_recv().unwrap();
        assert_eq!(queued.job_id, job_id);
        assert_eq!(queued.sandbox_id, sandbox_id);
    }

    #[tokio::test]
    async fn test_job_with_specific_sandbox() {
        let (scheduler, mut job_rx, tenant) = setup_test_scheduler().await;

        // First create a sandbox
        let metadata = scheduler
            .vm_manager
            .create_sandbox(tenant.id.clone(), Language::Python, None)
            .await
            .unwrap();

        // Submit job to that sandbox
        let request = ExecutionRequest::new(
            tenant.id.clone(),
            Language::Python,
            "print('hello')".to_string(),
        )
        .with_sandbox(metadata.sandbox_id.clone());

        let (_, sandbox_id) = scheduler.submit_job(&tenant, request).await.unwrap();

        assert_eq!(sandbox_id, metadata.sandbox_id);
    }

    #[tokio::test]
    async fn test_concurrency_limit() {
        let (scheduler, mut job_rx, tenant) = setup_test_scheduler().await;

        // Submit jobs up to concurrency limit
        for _ in 0..tenant.max_concurrency {
            let request = ExecutionRequest::new(
                tenant.id.clone(),
                Language::Python,
                "print('hello')".to_string(),
            );
            scheduler.submit_job(&tenant, request).await.unwrap();
        }

        // Next job should fail
        let request = ExecutionRequest::new(
            tenant.id.clone(),
            Language::Python,
            "print('hello')".to_string(),
        );

        let result = scheduler.submit_job(&tenant, request).await;
        assert!(result.is_err());
    }
}
