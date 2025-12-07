//! Job runner - background task that executes queued jobs.

use crate::db::{DbPool, JobRepo, SandboxRepo};
use crate::error::AppResult;
use crate::models::UpdateJob;
use crate::scheduler::{QueuedJob, Scheduler};
use crate::vm_manager::VmManager;
use sandbox_types::{ExecutionResult, SandboxState};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn, Instrument};

/// Job runner configuration.
#[derive(Debug, Clone)]
pub struct JobRunnerConfig {
    /// Number of worker tasks.
    pub workers: usize,

    /// Whether to retry failed jobs.
    pub retry_on_failure: bool,

    /// Maximum retries for a job.
    pub max_retries: u32,
}

impl Default for JobRunnerConfig {
    fn default() -> Self {
        Self {
            workers: 4,
            retry_on_failure: false,
            max_retries: 1,
        }
    }
}

/// Job runner manages background job execution.
pub struct JobRunner {
    db: Arc<DbPool>,
    vm_manager: Arc<VmManager>,
    scheduler: Arc<Scheduler>,
    config: JobRunnerConfig,
}

impl JobRunner {
    /// Create a new job runner.
    pub fn new(
        db: Arc<DbPool>,
        vm_manager: Arc<VmManager>,
        scheduler: Arc<Scheduler>,
        config: JobRunnerConfig,
    ) -> Self {
        Self {
            db,
            vm_manager,
            scheduler,
            config,
        }
    }

    /// Start the job runner with the given job receiver.
    pub async fn run(self, mut job_rx: mpsc::Receiver<QueuedJob>) {
        info!("Job runner started with {} workers", self.config.workers);

        // Create a semaphore to limit concurrent workers
        let semaphore = Arc::new(tokio::sync::Semaphore::new(self.config.workers));

        while let Some(job) = job_rx.recv().await {
            let permit = semaphore.clone().acquire_owned().await.unwrap();
            let runner = self.clone_for_worker();

            tokio::spawn(async move {
                let job_id = job.job_id.clone();
                let span = tracing::info_span!("job", id = %job_id);

                async {
                    debug!("Processing job");

                    match runner.execute_job(job).await {
                        Ok(_) => debug!("Job completed successfully"),
                        Err(e) => error!("Job failed: {}", e),
                    }

                    drop(permit);
                }
                .instrument(span)
                .await
            });
        }

        info!("Job runner shutting down");
    }

    /// Clone self for spawning a worker.
    fn clone_for_worker(&self) -> Self {
        Self {
            db: self.db.clone(),
            vm_manager: self.vm_manager.clone(),
            scheduler: self.scheduler.clone(),
            config: self.config.clone(),
        }
    }

    /// Execute a single job.
    async fn execute_job(&self, job: QueuedJob) -> AppResult<()> {
        let job_repo = JobRepo::new(&self.db);

        // Mark job as running
        job_repo.mark_started(&job.job_id).await?;

        info!(
            "Executing job {} in sandbox {} (language: {})",
            job.job_id, job.sandbox_id, job.language
        );

        // Execute the job
        let result = self
            .vm_manager
            .execute_job(
                &job.sandbox_id,
                job.job_id.clone(),
                job.language.clone(),
                job.code.clone(),
                job.deps.clone(),
                job.limits.clone(),
            )
            .await;

        // Handle result
        match result {
            Ok(execution_result) => {
                // Store result in database
                job_repo
                    .mark_completed(&job.job_id, &execution_result)
                    .await?;

                // Notify scheduler
                self.scheduler
                    .notify_completion(job.job_id.clone(), execution_result.clone());

                // Send result back to waiter
                let _ = job.result_tx.send(execution_result);

                Ok(())
            }
            Err(e) => {
                let error_msg = e.to_string();
                error!("Job {} execution failed: {}", job.job_id, error_msg);

                // Mark job as failed
                job_repo.mark_failed(&job.job_id, &error_msg).await?;

                // Send error result
                let error_result = ExecutionResult::error(job.job_id.clone(), error_msg);
                self.scheduler
                    .notify_completion(job.job_id.clone(), error_result.clone());
                let _ = job.result_tx.send(error_result);

                Ok(())
            }
        }
    }
}

/// Background task for cleaning up idle sandboxes.
pub async fn idle_sandbox_cleanup_task(
    vm_manager: Arc<VmManager>,
    idle_timeout_secs: u64,
    interval_secs: u64,
) {
    info!(
        "Starting idle sandbox cleanup task (timeout: {}s, interval: {}s)",
        idle_timeout_secs, interval_secs
    );

    let mut interval = tokio::time::interval(std::time::Duration::from_secs(interval_secs));

    loop {
        interval.tick().await;

        debug!("Running idle sandbox cleanup");
        match vm_manager.cleanup_idle_sandboxes(idle_timeout_secs as i64).await {
            Ok(cleaned) => {
                if cleaned > 0 {
                    info!("Cleaned up {} idle sandboxes", cleaned);
                }
            }
            Err(e) => {
                warn!("Error during idle sandbox cleanup: {}", e);
            }
        }
    }
}

/// Background task for health checking sandboxes.
pub async fn sandbox_health_check_task(
    db: Arc<DbPool>,
    vm_manager: Arc<VmManager>,
    interval_secs: u64,
) {
    info!(
        "Starting sandbox health check task (interval: {}s)",
        interval_secs
    );

    let mut interval = tokio::time::interval(std::time::Duration::from_secs(interval_secs));

    loop {
        interval.tick().await;

        debug!("Running sandbox health check");

        let sandbox_repo = SandboxRepo::new(&db);

        // Get all non-terminal sandboxes
        // Note: In a real implementation, we'd have a more efficient query
        // This is simplified for demonstration

        // For now, just check if VM manager is healthy
        if let Err(e) = vm_manager.health_check().await {
            warn!("VM manager health check failed: {}", e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DatabaseConfig, PathsConfig};
    use crate::db::{init_pool, run_migrations, TenantRepo};
    use crate::models::CreateTenant;
    use crate::scheduler::{Scheduler, SchedulerConfig};
    use sandbox_types::{Language, ResourceLimits, TenantId};
    use std::path::PathBuf;
    use tokio::sync::oneshot;
    use vm_backend_firecracker::MockVmBackend;

    async fn setup_test_runner() -> (JobRunner, mpsc::Sender<QueuedJob>) {
        let config = DatabaseConfig {
            url: "sqlite::memory:".to_string(),
            max_connections: 1,
            min_connections: 1,
            connect_timeout_secs: 5,
            run_migrations: true,
        };

        let pool = Arc::new(init_pool(&config).await.unwrap());
        run_migrations(&pool).await.unwrap();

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

        let scheduler_config = SchedulerConfig::default();
        let (scheduler, _) = Scheduler::new(pool.clone(), vm_manager.clone(), scheduler_config);
        let scheduler = Arc::new(scheduler);

        let (job_tx, job_rx) = mpsc::channel(100);

        let runner = JobRunner::new(
            pool,
            vm_manager,
            scheduler,
            JobRunnerConfig::default(),
        );

        // Start runner in background
        tokio::spawn(runner.run(job_rx));

        // Return a new runner for assertions and the sender
        let config = DatabaseConfig {
            url: "sqlite::memory:".to_string(),
            max_connections: 1,
            min_connections: 1,
            connect_timeout_secs: 5,
            run_migrations: true,
        };
        let pool = Arc::new(init_pool(&config).await.unwrap());
        run_migrations(&pool).await.unwrap();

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

        let scheduler_config = SchedulerConfig::default();
        let (scheduler, _) = Scheduler::new(pool.clone(), vm_manager.clone(), scheduler_config);

        let runner = JobRunner::new(
            pool,
            vm_manager,
            Arc::new(scheduler),
            JobRunnerConfig::default(),
        );

        (runner, job_tx)
    }

    #[tokio::test]
    async fn test_job_runner_config() {
        let config = JobRunnerConfig::default();
        assert_eq!(config.workers, 4);
        assert!(!config.retry_on_failure);
    }
}
