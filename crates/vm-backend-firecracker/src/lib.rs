//! Firecracker micro-VM backend for the sandbox orchestrator.
//!
//! This crate provides the `VmBackend` trait and a Firecracker-specific
//! implementation for managing micro-VMs that execute sandboxed code.
//!
//! # Architecture
//!
//! The backend manages the lifecycle of Firecracker micro-VMs:
//! 1. Spawning VMs with configured resources (CPU, memory)
//! 2. Communicating with the guest agent via VSOCK
//! 3. Sending jobs and receiving results
//! 4. Cleaning up VMs when done
//!
//! # Platform Support
//!
//! - **Linux**: Full Firecracker support with VSOCK communication
//! - **Other platforms**: Mock implementation for development/testing

mod error;
mod firecracker_backend;
mod firecracker_client;
mod vm_config;
mod vm_instance;
mod vsock;

pub use error::{VmError, VmResult};
pub use firecracker_backend::{FirecrackerBackend, FirecrackerBackendBuilder};
pub use vm_config::VmConfig;
pub use vm_instance::VmInstance;

use async_trait::async_trait;
use sandbox_types::{JobId, VmJobRequest, VmJobResult};
use std::time::Duration;

/// Trait for VM backend implementations.
///
/// This trait defines the interface for managing virtual machines
/// that execute sandboxed code. The primary implementation is
/// `FirecrackerBackend` for Linux systems.
#[async_trait]
pub trait VmBackend: Send + Sync {
    /// Spawn a new virtual machine with the given configuration.
    ///
    /// This will:
    /// 1. Create the VM's working directory
    /// 2. Start the Firecracker process
    /// 3. Configure the VM via Firecracker's API
    /// 4. Boot the VM
    /// 5. Wait for the guest agent to become ready
    async fn spawn_vm(&self, cfg: &VmConfig) -> VmResult<VmInstance>;

    /// Send a job to the VM for execution.
    ///
    /// The job is sent to the guest agent via VSOCK. The agent will
    /// install dependencies, execute the code, and prepare the result.
    async fn send_job(&self, vm: &VmInstance, job: &VmJobRequest) -> VmResult<()>;

    /// Wait for a job result from the VM.
    ///
    /// This blocks until either:
    /// - The job completes and returns a result
    /// - The timeout expires (returns `VmError::Timeout`)
    /// - An error occurs
    async fn wait_for_result(
        &self,
        vm: &VmInstance,
        job_id: &JobId,
        timeout: Duration,
    ) -> VmResult<VmJobResult>;

    /// Execute a job and wait for the result in one operation.
    ///
    /// This is a convenience method that combines `send_job` and
    /// `wait_for_result`.
    async fn execute_job(
        &self,
        vm: &VmInstance,
        job: &VmJobRequest,
        timeout: Duration,
    ) -> VmResult<VmJobResult> {
        self.send_job(vm, job).await?;
        self.wait_for_result(vm, &job.job_id, timeout).await
    }

    /// Terminate a virtual machine.
    ///
    /// This will:
    /// 1. Send SIGTERM to the Firecracker process
    /// 2. Wait briefly for graceful shutdown
    /// 3. Send SIGKILL if necessary
    /// 4. Clean up the VM's working directory
    async fn kill_vm(&self, vm: VmInstance) -> VmResult<()>;

    /// Check if a VM is still alive.
    ///
    /// Returns `true` if the Firecracker process is still running.
    async fn is_alive(&self, vm: &VmInstance) -> bool;

    /// Get health status of the backend.
    async fn health_check(&self) -> VmResult<()>;
}

/// Mock VM backend for testing and non-Linux development.
#[derive(Debug, Clone)]
pub struct MockVmBackend {
    /// Simulated execution delay in milliseconds.
    pub delay_ms: u64,
    /// Whether to simulate failures.
    pub fail_spawn: bool,
    /// Whether to simulate timeouts.
    pub simulate_timeout: bool,
}

impl Default for MockVmBackend {
    fn default() -> Self {
        Self {
            delay_ms: 100,
            fail_spawn: false,
            simulate_timeout: false,
        }
    }
}

#[async_trait]
impl VmBackend for MockVmBackend {
    async fn spawn_vm(&self, cfg: &VmConfig) -> VmResult<VmInstance> {
        if self.fail_spawn {
            return Err(VmError::ProcessSpawnError(
                "Simulated spawn failure".to_string(),
            ));
        }

        tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;

        Ok(VmInstance {
            sandbox_id: cfg.vm_id.clone(),
            vm_pid: 12345,
            api_socket_path: cfg.api_socket_path.clone(),
            vsock_cid: cfg.vsock_cid,
            created_at: chrono::Utc::now(),
            state_dir: cfg.state_dir.clone(),
        })
    }

    async fn send_job(&self, _vm: &VmInstance, _job: &VmJobRequest) -> VmResult<()> {
        tokio::time::sleep(Duration::from_millis(10)).await;
        Ok(())
    }

    async fn wait_for_result(
        &self,
        _vm: &VmInstance,
        job_id: &JobId,
        timeout: Duration,
    ) -> VmResult<VmJobResult> {
        if self.simulate_timeout {
            tokio::time::sleep(timeout).await;
            return Err(VmError::Timeout(timeout.as_millis() as u64));
        }

        tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;

        Ok(VmJobResult {
            job_id: job_id.clone(),
            exit_code: 0,
            stdout: "Mock output\n".to_string(),
            stderr: String::new(),
            duration_ms: self.delay_ms,
        })
    }

    async fn kill_vm(&self, _vm: VmInstance) -> VmResult<()> {
        tokio::time::sleep(Duration::from_millis(10)).await;
        Ok(())
    }

    async fn is_alive(&self, _vm: &VmInstance) -> bool {
        true
    }

    async fn health_check(&self) -> VmResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sandbox_types::{Language, ResourceLimits, SandboxId};
    use std::path::PathBuf;

    fn test_config() -> VmConfig {
        VmConfig {
            vm_id: SandboxId::new(),
            memory_mb: 128,
            vcpu_count: 1,
            kernel_image_path: PathBuf::from("/tmp/vmlinux"),
            rootfs_path: PathBuf::from("/tmp/rootfs.ext4"),
            firecracker_binary: PathBuf::from("/usr/bin/firecracker"),
            jailer_binary: None,
            state_dir: PathBuf::from("/tmp/sandbox-test"),
            api_socket_path: PathBuf::from("/tmp/sandbox-test/api.sock"),
            vsock_cid: 3,
            boot_args: String::new(),
            env: std::collections::HashMap::new(),
        }
    }

    #[tokio::test]
    async fn test_mock_backend_spawn() {
        let backend = MockVmBackend::default();
        let cfg = test_config();

        let vm = backend.spawn_vm(&cfg).await.unwrap();
        assert_eq!(vm.sandbox_id, cfg.vm_id);
        assert!(backend.is_alive(&vm).await);
    }

    #[tokio::test]
    async fn test_mock_backend_execute_job() {
        let backend = MockVmBackend::default();
        let cfg = test_config();
        let vm = backend.spawn_vm(&cfg).await.unwrap();

        let job = VmJobRequest {
            job_id: JobId::new(),
            language: Language::Python,
            code: "print('hello')".to_string(),
            deps: vec![],
            limits: ResourceLimits::default(),
        };

        let result = backend
            .execute_job(&vm, &job, Duration::from_secs(30))
            .await
            .unwrap();

        assert_eq!(result.exit_code, 0);
        assert!(!result.stdout.is_empty());
    }

    #[tokio::test]
    async fn test_mock_backend_timeout() {
        let backend = MockVmBackend {
            simulate_timeout: true,
            ..Default::default()
        };
        let cfg = test_config();
        let vm = backend.spawn_vm(&cfg).await.unwrap();

        let job = VmJobRequest {
            job_id: JobId::new(),
            language: Language::Python,
            code: "while True: pass".to_string(),
            deps: vec![],
            limits: ResourceLimits::default(),
        };

        let result = backend
            .execute_job(&vm, &job, Duration::from_millis(100))
            .await;

        assert!(matches!(result, Err(VmError::Timeout(_))));
    }
}
