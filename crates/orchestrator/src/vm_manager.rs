//! VM manager for sandbox lifecycle management.

use crate::config::PathsConfig;
use crate::db::{DbPool, SandboxRepo};
use crate::error::{AppError, AppResult};
use crate::models::{CreateSandbox, UpdateSandbox};
use dashmap::DashMap;
use sandbox_types::{
    ExecutionResult, JobId, Language, ResourceLimits, SandboxId, SandboxMetadata, SandboxState,
    TenantId, VmJobRequest,
};
use std::sync::Arc;
use std::time::Duration;
use tracing::{debug, error, info, warn};
use vm_backend_firecracker::{
    FirecrackerBackend, FirecrackerBackendBuilder, VmBackend, VmConfig, VmInstance,
};

/// VM Manager handles the lifecycle of Firecracker micro-VMs.
pub struct VmManager {
    /// The VM backend (Firecracker or Mock).
    backend: Arc<dyn VmBackend>,

    /// Database pool for persistence.
    db: Arc<DbPool>,

    /// Active VM instances indexed by sandbox ID.
    instances: DashMap<SandboxId, VmInstance>,

    /// Path configuration.
    paths: PathsConfig,

    /// Default resource limits.
    default_limits: ResourceLimits,
}

impl VmManager {
    /// Create a new VM manager with Firecracker backend.
    pub fn new(db: Arc<DbPool>, paths: PathsConfig, default_limits: ResourceLimits) -> Self {
        let backend = FirecrackerBackendBuilder::new(
            paths.kernel_image.clone(),
            paths.rootfs_image.clone(),
            paths.firecracker_binary.clone(),
            paths.vm_state_base_dir.clone(),
        )
        .default_memory_mb(default_limits.memory_mb)
        .default_vcpu_count(default_limits.cpu_cores.ceil() as u32)
        .build();

        Self {
            backend: Arc::new(backend),
            db,
            instances: DashMap::new(),
            paths,
            default_limits,
        }
    }

    /// Create a VM manager with a custom backend (for testing).
    pub fn with_backend(
        backend: Arc<dyn VmBackend>,
        db: Arc<DbPool>,
        paths: PathsConfig,
        default_limits: ResourceLimits,
    ) -> Self {
        Self {
            backend,
            db,
            instances: DashMap::new(),
            paths,
            default_limits,
        }
    }

    /// Create a new sandbox.
    pub async fn create_sandbox(
        &self,
        tenant_id: TenantId,
        language: Language,
        limits: Option<ResourceLimits>,
    ) -> AppResult<SandboxMetadata> {
        let sandbox_id = SandboxId::new();
        let resource_limits = limits.unwrap_or_else(|| self.default_limits.clone());

        info!(
            "Creating sandbox {} for tenant {} ({})",
            sandbox_id, tenant_id, language
        );

        // Create database record
        let sandbox_repo = SandboxRepo::new(&self.db);
        let sandbox_row = sandbox_repo
            .create(CreateSandbox {
                sandbox_id: sandbox_id.clone(),
                tenant_id: tenant_id.clone(),
                language: language.clone(),
                resource_limits: resource_limits.clone(),
            })
            .await?;

        // Create VM configuration
        let vm_config = self.create_vm_config(&sandbox_id, &resource_limits);

        // Spawn the VM
        match self.spawn_vm(&sandbox_id, vm_config).await {
            Ok(instance) => {
                // Update database with VM info
                sandbox_repo
                    .update(
                        &sandbox_id,
                        UpdateSandbox::with_vm_info(
                            SandboxState::Ready,
                            instance.vm_pid,
                            instance.vsock_cid,
                        ),
                    )
                    .await?;

                // Store instance
                self.instances.insert(sandbox_id.clone(), instance);

                // Return metadata
                let mut metadata = sandbox_row.to_metadata();
                metadata.state = SandboxState::Ready;

                info!("Sandbox {} created and ready", sandbox_id);
                Ok(metadata)
            }
            Err(e) => {
                error!("Failed to spawn VM for sandbox {}: {}", sandbox_id, e);

                // Mark sandbox as failed
                sandbox_repo
                    .update_state(&sandbox_id, SandboxState::Failed)
                    .await?;

                Err(AppError::sandbox_error(format!(
                    "Failed to create sandbox: {}",
                    e
                )))
            }
        }
    }

    /// Spawn a VM using the backend.
    async fn spawn_vm(&self, sandbox_id: &SandboxId, config: VmConfig) -> AppResult<VmInstance> {
        self.backend
            .spawn_vm(&config)
            .await
            .map_err(|e| AppError::sandbox_error(e.to_string()))
    }

    /// Create VM configuration for a sandbox.
    fn create_vm_config(&self, sandbox_id: &SandboxId, limits: &ResourceLimits) -> VmConfig {
        // Generate a unique VSOCK CID based on sandbox ID
        let cid = 3 + (sandbox_id.0.as_u128() % 1000) as u32;

        let state_dir = self.paths.vm_state_base_dir.join(sandbox_id.to_string());
        let api_socket_path = state_dir.join("firecracker.sock");

        VmConfig {
            vm_id: sandbox_id.clone(),
            memory_mb: limits.memory_mb,
            vcpu_count: limits.cpu_cores.ceil() as u32,
            kernel_image_path: self.paths.kernel_image.clone(),
            rootfs_path: self.paths.rootfs_image.clone(),
            firecracker_binary: self.paths.firecracker_binary.clone(),
            jailer_binary: self.paths.jailer_binary.clone(),
            state_dir,
            api_socket_path,
            vsock_cid: cid,
            boot_args: "console=ttyS0 reboot=k panic=1 pci=off".to_string(),
            env: std::collections::HashMap::new(),
        }
    }

    /// Get a sandbox by ID.
    pub async fn get_sandbox(&self, sandbox_id: &SandboxId) -> AppResult<Option<SandboxMetadata>> {
        let sandbox_repo = SandboxRepo::new(&self.db);
        let row = sandbox_repo.find_by_id(sandbox_id).await?;
        Ok(row.map(|r| r.to_metadata()))
    }

    /// List sandboxes for a tenant.
    pub async fn list_sandboxes(&self, tenant_id: &TenantId) -> AppResult<Vec<SandboxMetadata>> {
        let sandbox_repo = SandboxRepo::new(&self.db);
        let rows = sandbox_repo.list_for_tenant(tenant_id).await?;
        Ok(rows.into_iter().map(|r| r.to_metadata()).collect())
    }

    /// Destroy a sandbox.
    pub async fn destroy_sandbox(&self, sandbox_id: &SandboxId) -> AppResult<()> {
        info!("Destroying sandbox {}", sandbox_id);

        // Remove from instances map and kill VM if running
        if let Some((_, instance)) = self.instances.remove(sandbox_id) {
            if let Err(e) = self.backend.kill_vm(instance).await {
                warn!("Error killing VM for sandbox {}: {}", sandbox_id, e);
            }
        }

        // Update database
        let sandbox_repo = SandboxRepo::new(&self.db);
        sandbox_repo.update(sandbox_id, UpdateSandbox::stopped()).await?;

        info!("Sandbox {} destroyed", sandbox_id);
        Ok(())
    }

    /// Execute a job in a sandbox.
    pub async fn execute_job(
        &self,
        sandbox_id: &SandboxId,
        job_id: JobId,
        language: Language,
        code: String,
        deps: Vec<String>,
        limits: ResourceLimits,
    ) -> AppResult<ExecutionResult> {
        debug!("Executing job {} in sandbox {}", job_id, sandbox_id);

        // Get VM instance
        let instance = self
            .instances
            .get(sandbox_id)
            .ok_or_else(|| AppError::not_found(format!("Sandbox {} not found", sandbox_id)))?;

        // Mark sandbox as busy
        let sandbox_repo = SandboxRepo::new(&self.db);
        sandbox_repo
            .update_state(sandbox_id, SandboxState::Busy)
            .await?;

        // Create job request
        let job_request = VmJobRequest {
            job_id: job_id.clone(),
            language,
            code,
            deps,
            limits: limits.clone(),
        };

        // Execute with timeout
        let timeout = Duration::from_millis(limits.timeout_ms);
        let result = self
            .backend
            .execute_job(&instance, &job_request, timeout)
            .await;

        // Mark sandbox as ready again
        sandbox_repo
            .update(
                sandbox_id,
                UpdateSandbox {
                    state: Some(SandboxState::Ready),
                    last_job_at: Some(chrono::Utc::now()),
                    ..Default::default()
                },
            )
            .await?;

        match result {
            Ok(vm_result) => {
                debug!(
                    "Job {} completed with exit code {}",
                    job_id, vm_result.exit_code
                );
                Ok(vm_result.into_execution_result())
            }
            Err(e) => {
                error!("Job {} failed: {}", job_id, e);

                // Check if VM died
                if e.is_vm_dead() {
                    warn!("VM for sandbox {} died, marking as failed", sandbox_id);
                    sandbox_repo
                        .update_state(sandbox_id, SandboxState::Failed)
                        .await?;
                    self.instances.remove(sandbox_id);
                }

                // Return error result
                if matches!(e, vm_backend_firecracker::VmError::Timeout(_)) {
                    Ok(ExecutionResult::timeout(
                        job_id,
                        limits.timeout_ms,
                        String::new(),
                        "Execution timed out".to_string(),
                    ))
                } else {
                    Ok(ExecutionResult::error(job_id, e.to_string()))
                }
            }
        }
    }

    /// Check if a sandbox is alive.
    pub async fn is_sandbox_alive(&self, sandbox_id: &SandboxId) -> bool {
        if let Some(instance) = self.instances.get(sandbox_id) {
            self.backend.is_alive(&instance).await
        } else {
            false
        }
    }

    /// Get the number of active sandboxes.
    pub fn active_sandbox_count(&self) -> usize {
        self.instances.len()
    }

    /// Clean up idle sandboxes.
    pub async fn cleanup_idle_sandboxes(&self, idle_timeout_secs: i64) -> AppResult<usize> {
        let sandbox_repo = SandboxRepo::new(&self.db);
        let idle_sandboxes = sandbox_repo.list_idle_sandboxes(idle_timeout_secs).await?;

        let mut cleaned = 0;
        for sandbox in idle_sandboxes {
            let sandbox_id = sandbox.sandbox_id();
            debug!("Cleaning up idle sandbox {}", sandbox_id);

            if let Err(e) = self.destroy_sandbox(&sandbox_id).await {
                warn!("Failed to cleanup sandbox {}: {}", sandbox_id, e);
            } else {
                cleaned += 1;
            }
        }

        if cleaned > 0 {
            info!("Cleaned up {} idle sandboxes", cleaned);
        }

        Ok(cleaned)
    }

    /// Health check for the VM manager.
    pub async fn health_check(&self) -> AppResult<()> {
        self.backend
            .health_check()
            .await
            .map_err(|e| AppError::internal(format!("VM backend health check failed: {}", e)))
    }

    /// Shutdown all VMs.
    pub async fn shutdown_all(&self) -> AppResult<()> {
        info!("Shutting down all VMs...");

        let sandbox_ids: Vec<_> = self
            .instances
            .iter()
            .map(|entry| entry.key().clone())
            .collect();

        for sandbox_id in sandbox_ids {
            if let Err(e) = self.destroy_sandbox(&sandbox_id).await {
                error!("Error shutting down sandbox {}: {}", sandbox_id, e);
            }
        }

        info!("All VMs shut down");
        Ok(())
    }
}

impl Drop for VmManager {
    fn drop(&mut self) {
        // Log warning about orphaned VMs
        let count = self.instances.len();
        if count > 0 {
            warn!(
                "VmManager dropped with {} active VMs - they will be orphaned",
                count
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{init_pool, run_migrations};
    use crate::config::DatabaseConfig;
    use std::path::PathBuf;
    use vm_backend_firecracker::MockVmBackend;

    async fn setup_test_manager() -> VmManager {
        let config = DatabaseConfig {
            url: "sqlite::memory:".to_string(),
            max_connections: 1,
            min_connections: 1,
            connect_timeout_secs: 5,
            run_migrations: true,
        };

        let pool = init_pool(&config).await.unwrap();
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

        VmManager::with_backend(backend, Arc::new(pool), paths, limits)
    }

    #[tokio::test]
    async fn test_create_sandbox() {
        let manager = setup_test_manager().await;

        let metadata = manager
            .create_sandbox(TenantId::new(), Language::Python, None)
            .await
            .unwrap();

        assert_eq!(metadata.state, SandboxState::Ready);
        assert_eq!(manager.active_sandbox_count(), 1);
    }

    #[tokio::test]
    async fn test_destroy_sandbox() {
        let manager = setup_test_manager().await;

        let metadata = manager
            .create_sandbox(TenantId::new(), Language::Python, None)
            .await
            .unwrap();

        assert_eq!(manager.active_sandbox_count(), 1);

        manager.destroy_sandbox(&metadata.sandbox_id).await.unwrap();

        assert_eq!(manager.active_sandbox_count(), 0);
    }

    #[tokio::test]
    async fn test_execute_job() {
        let manager = setup_test_manager().await;

        let metadata = manager
            .create_sandbox(TenantId::new(), Language::Python, None)
            .await
            .unwrap();

        let result = manager
            .execute_job(
                &metadata.sandbox_id,
                JobId::new(),
                Language::Python,
                "print('hello')".to_string(),
                vec![],
                ResourceLimits::default(),
            )
            .await
            .unwrap();

        assert_eq!(result.exit_code, 0);
    }

    #[tokio::test]
    async fn test_list_sandboxes() {
        let manager = setup_test_manager().await;
        let tenant_id = TenantId::new();

        // Create two sandboxes
        manager
            .create_sandbox(tenant_id.clone(), Language::Python, None)
            .await
            .unwrap();
        manager
            .create_sandbox(tenant_id.clone(), Language::Python, None)
            .await
            .unwrap();

        let sandboxes = manager.list_sandboxes(&tenant_id).await.unwrap();
        assert_eq!(sandboxes.len(), 2);
    }
}
