//! Firecracker VM backend implementation.

use crate::error::{VmError, VmResult};
use crate::firecracker_client::{BootSource, Drive, FirecrackerClient, MachineConfig, Vsock};
use crate::vm_config::{VmConfig, VmConfigBuilder};
use crate::vm_instance::VmInstance;
use crate::vsock::VsockClient;
use crate::VmBackend;

use async_trait::async_trait;
use parking_lot::RwLock;
use sandbox_types::{JobId, ResourceLimits, SandboxId, VmJobRequest, VmJobResult};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{Child, Command};
use tracing::{debug, error, info, warn};

/// Firecracker-based VM backend.
///
/// This backend manages Firecracker micro-VMs for executing sandboxed code.
/// Each VM runs a guest agent that accepts job requests via VSOCK.
pub struct FirecrackerBackend {
    /// Configuration builder for creating new VMs.
    config_builder: VmConfigBuilder,

    /// Counter for generating unique VSOCK CIDs.
    /// CIDs must be >= 3 (0, 1, 2 are reserved).
    next_cid: AtomicU32,

    /// Active VM processes indexed by sandbox ID.
    processes: Arc<RwLock<HashMap<SandboxId, VmProcess>>>,

    /// Timeout for waiting for agent to become ready.
    agent_ready_timeout: Duration,

    /// Maximum number of attempts to connect to agent.
    agent_connect_retries: u32,
}

/// Internal state for a running VM process.
struct VmProcess {
    child: Child,
    instance: VmInstance,
}

impl FirecrackerBackend {
    /// Create a new Firecracker backend.
    pub fn new(config_builder: VmConfigBuilder) -> Self {
        Self {
            config_builder,
            next_cid: AtomicU32::new(3), // Start at 3 (0, 1, 2 are reserved)
            processes: Arc::new(RwLock::new(HashMap::new())),
            agent_ready_timeout: Duration::from_secs(30),
            agent_connect_retries: 10,
        }
    }

    /// Create a backend with custom timeouts.
    pub fn with_timeouts(
        config_builder: VmConfigBuilder,
        agent_ready_timeout: Duration,
        agent_connect_retries: u32,
    ) -> Self {
        Self {
            config_builder,
            next_cid: AtomicU32::new(3),
            processes: Arc::new(RwLock::new(HashMap::new())),
            agent_ready_timeout,
            agent_connect_retries,
        }
    }

    /// Allocate a new VSOCK CID.
    fn allocate_cid(&self) -> u32 {
        self.next_cid.fetch_add(1, Ordering::SeqCst)
    }

    /// Create a VM configuration for a new sandbox.
    pub fn create_config(&self, sandbox_id: SandboxId, limits: &ResourceLimits) -> VmConfig {
        let cid = self.allocate_cid();
        let vcpu_count = limits.cpu_cores.ceil() as u32;

        self.config_builder
            .build_with_resources(sandbox_id, cid, limits.memory_mb, vcpu_count)
    }

    /// Start the Firecracker process.
    async fn start_firecracker_process(&self, config: &VmConfig) -> VmResult<Child> {
        // Create the state directory
        tokio::fs::create_dir_all(&config.state_dir)
            .await
            .map_err(|e| {
                VmError::spawn_error(format!(
                    "Failed to create state dir {:?}: {}",
                    config.state_dir, e
                ))
            })?;

        // Check if firecracker binary exists
        if !config.firecracker_binary.exists() {
            return Err(VmError::FirecrackerBinaryError(format!(
                "Firecracker binary not found at {:?}",
                config.firecracker_binary
            )));
        }

        // Build the command
        let mut cmd = if let Some(ref jailer) = config.jailer_binary {
            // Use jailer for production
            self.build_jailer_command(config, jailer)?
        } else {
            // Direct firecracker for development
            self.build_direct_command(config)?
        };

        info!(
            "Starting Firecracker for sandbox {} (CID: {})",
            config.vm_id, config.vsock_cid
        );

        // Spawn the process
        let child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| VmError::spawn_error(format!("Failed to spawn Firecracker: {}", e)))?;

        Ok(child)
    }

    /// Build command for running Firecracker directly (development mode).
    fn build_direct_command(&self, config: &VmConfig) -> VmResult<Command> {
        let mut cmd = Command::new(&config.firecracker_binary);
        cmd.arg("--api-sock")
            .arg(&config.api_socket_path)
            .arg("--level")
            .arg("Warning");

        // Set working directory
        cmd.current_dir(&config.state_dir);

        Ok(cmd)
    }

    /// Build command for running Firecracker via jailer (production mode).
    fn build_jailer_command(&self, config: &VmConfig, jailer: &PathBuf) -> VmResult<Command> {
        let vm_id = config.vm_id.to_string();

        let mut cmd = Command::new(jailer);
        cmd.arg("--id")
            .arg(&vm_id)
            .arg("--exec-file")
            .arg(&config.firecracker_binary)
            .arg("--uid")
            .arg("1000") // Should be configurable
            .arg("--gid")
            .arg("1000")
            .arg("--chroot-base-dir")
            .arg(&config.state_dir)
            .arg("--")
            .arg("--api-sock")
            .arg(&config.api_socket_path);

        Ok(cmd)
    }

    /// Configure the VM via Firecracker API.
    async fn configure_vm(&self, config: &VmConfig) -> VmResult<()> {
        // Wait for the API socket to become available
        self.wait_for_api_socket(&config.api_socket_path).await?;

        let client = FirecrackerClient::new(&config.api_socket_path);

        // Configure machine
        debug!("Configuring machine: {} MB RAM, {} vCPUs", config.memory_mb, config.vcpu_count);
        client
            .configure_machine(&MachineConfig {
                vcpu_count: config.vcpu_count,
                mem_size_mib: config.memory_mb,
                smt: Some(false),
            })
            .await?;

        // Configure boot source
        debug!("Configuring boot source: {:?}", config.kernel_image_path);
        client
            .configure_boot_source(&BootSource {
                kernel_image_path: config.kernel_image_path.to_string_lossy().to_string(),
                boot_args: Some(config.boot_args.clone()),
                initrd_path: None,
            })
            .await?;

        // Configure root drive
        debug!("Configuring rootfs: {:?}", config.rootfs_path);
        client
            .configure_drive(
                "rootfs",
                &Drive {
                    drive_id: "rootfs".to_string(),
                    path_on_host: config.rootfs_path.to_string_lossy().to_string(),
                    is_root_device: true,
                    is_read_only: false, // Allow writes for pip cache, etc.
                    partuuid: None,
                    rate_limiter: None,
                },
            )
            .await?;

        // Configure VSOCK
        let vsock_uds = config.vsock_uds_path();
        debug!("Configuring VSOCK: CID={}, UDS={:?}", config.vsock_cid, vsock_uds);
        client
            .configure_vsock(
                "vsock0",
                &Vsock {
                    guest_cid: config.vsock_cid,
                    uds_path: vsock_uds.to_string_lossy().to_string(),
                },
            )
            .await?;

        Ok(())
    }

    /// Wait for the API socket to become available.
    async fn wait_for_api_socket(&self, socket_path: &PathBuf) -> VmResult<()> {
        let timeout = Duration::from_secs(10);
        let start = std::time::Instant::now();
        let interval = Duration::from_millis(100);

        while start.elapsed() < timeout {
            if socket_path.exists() {
                debug!("API socket is ready: {:?}", socket_path);
                return Ok(());
            }
            tokio::time::sleep(interval).await;
        }

        Err(VmError::Timeout(timeout.as_millis() as u64))
    }

    /// Boot the VM.
    async fn boot_vm(&self, config: &VmConfig) -> VmResult<()> {
        let client = FirecrackerClient::new(&config.api_socket_path);

        info!("Booting VM {}", config.vm_id);
        client.start_instance().await?;

        Ok(())
    }

    /// Wait for the guest agent to become ready.
    async fn wait_for_agent(&self, config: &VmConfig) -> VmResult<()> {
        let vsock_client = VsockClient::new(config.vsock_cid, config.vsock_uds_path());
        let interval = Duration::from_millis(500);

        info!(
            "Waiting for agent on VM {} (vsock path: {:?})",
            config.vm_id,
            config.vsock_uds_path()
        );

        // Wait for VM to boot before trying to connect
        // The kernel + init takes about 1.5-2 seconds
        tokio::time::sleep(Duration::from_secs(2)).await;

        for attempt in 0..self.agent_connect_retries {
            match vsock_client.ping(Duration::from_secs(2)).await {
                Ok(()) => {
                    info!(
                        "Guest agent ready for VM {} (attempt {})",
                        config.vm_id,
                        attempt + 1
                    );
                    return Ok(());
                }
                Err(e) => {
                    info!(
                        "Agent not ready yet (attempt {}/{}): {}",
                        attempt + 1,
                        self.agent_connect_retries,
                        e
                    );
                    tokio::time::sleep(interval).await;
                }
            }
        }

        Err(VmError::AgentNotResponding)
    }

    /// Clean up VM resources.
    async fn cleanup_vm(&self, sandbox_id: &SandboxId, state_dir: &PathBuf) -> VmResult<()> {
        // Remove from active processes
        self.processes.write().remove(sandbox_id);

        // Clean up state directory
        if state_dir.exists() {
            if let Err(e) = tokio::fs::remove_dir_all(state_dir).await {
                warn!(
                    "Failed to clean up state dir {:?}: {}",
                    state_dir, e
                );
            }
        }

        Ok(())
    }
}

#[async_trait]
impl VmBackend for FirecrackerBackend {
    async fn spawn_vm(&self, cfg: &VmConfig) -> VmResult<VmInstance> {
        // Validate configuration
        cfg.validate()
            .map_err(|e| VmError::config_error(e))?;

        // Check required files exist
        if !cfg.kernel_image_path.exists() {
            return Err(VmError::FileNotFound(cfg.kernel_image_path.clone()));
        }
        if !cfg.rootfs_path.exists() {
            return Err(VmError::FileNotFound(cfg.rootfs_path.clone()));
        }

        // Start Firecracker process
        let mut child = self.start_firecracker_process(cfg).await?;
        let pid = child.id().unwrap_or(0);

        debug!("Firecracker process started with PID {}", pid);

        // Configure the VM
        if let Err(e) = self.configure_vm(cfg).await {
            // Kill the process if configuration fails
            let _ = child.kill().await;
            return Err(e);
        }

        // Boot the VM
        if let Err(e) = self.boot_vm(cfg).await {
            let _ = child.kill().await;
            return Err(e);
        }

        // Wait for agent to be ready
        if let Err(e) = self.wait_for_agent(cfg).await {
            let _ = child.kill().await;
            return Err(e);
        }

        // Create instance
        let instance = VmInstance::new(
            cfg.vm_id.clone(),
            pid,
            cfg.api_socket_path.clone(),
            cfg.vsock_cid,
            cfg.state_dir.clone(),
        );

        // Store process
        self.processes.write().insert(
            cfg.vm_id.clone(),
            VmProcess {
                child,
                instance: instance.clone(),
            },
        );

        info!(
            "VM {} spawned successfully (PID: {}, CID: {})",
            cfg.vm_id, pid, cfg.vsock_cid
        );

        Ok(instance)
    }

    async fn send_job(&self, vm: &VmInstance, job: &VmJobRequest) -> VmResult<()> {
        let vsock_client = VsockClient::new(vm.vsock_cid, vm.vsock_uds_path());
        vsock_client.send_job(job).await
    }

    async fn wait_for_result(
        &self,
        vm: &VmInstance,
        _job_id: &JobId,
        timeout: Duration,
    ) -> VmResult<VmJobResult> {
        let vsock_client = VsockClient::new(vm.vsock_cid, vm.vsock_uds_path());
        vsock_client.wait_for_result(timeout).await
    }

    async fn execute_job(
        &self,
        vm: &VmInstance,
        job: &VmJobRequest,
        timeout: Duration,
    ) -> VmResult<VmJobResult> {
        let vsock_client = VsockClient::new(vm.vsock_cid, vm.vsock_uds_path());
        vsock_client.execute_job(job, timeout).await
    }

    async fn kill_vm(&self, vm: VmInstance) -> VmResult<()> {
        info!("Killing VM {}", vm.sandbox_id);

        // Get the process
        let mut process = self.processes.write().remove(&vm.sandbox_id);

        if let Some(ref mut proc) = process {
            // Try graceful shutdown first
            #[cfg(target_os = "linux")]
            {
                use nix::sys::signal::{kill, Signal};
                use nix::unistd::Pid;

                let pid = Pid::from_raw(proc.instance.vm_pid as i32);
                if kill(pid, Signal::SIGTERM).is_ok() {
                    // Wait briefly for graceful shutdown
                    tokio::select! {
                        _ = proc.child.wait() => {
                            debug!("VM {} shut down gracefully", vm.sandbox_id);
                        }
                        _ = tokio::time::sleep(Duration::from_secs(5)) => {
                            // Force kill
                            warn!("VM {} did not shut down gracefully, sending SIGKILL", vm.sandbox_id);
                            let _ = kill(pid, Signal::SIGKILL);
                            let _ = proc.child.wait().await;
                        }
                    }
                }
            }

            #[cfg(not(target_os = "linux"))]
            {
                // On non-Linux, just kill the process
                let _ = proc.child.kill().await;
            }
        }

        // Clean up resources
        self.cleanup_vm(&vm.sandbox_id, &vm.state_dir).await?;

        info!("VM {} terminated and cleaned up", vm.sandbox_id);
        Ok(())
    }

    async fn is_alive(&self, vm: &VmInstance) -> bool {
        // Check if process is in our map
        let has_process = self.processes.read().contains_key(&vm.sandbox_id);
        if !has_process {
            return false;
        }

        // Check if the process is actually running
        vm.is_process_running()
    }

    async fn health_check(&self) -> VmResult<()> {
        // Check if firecracker binary exists
        let config = self.config_builder.build(SandboxId::new(), 3);
        if !config.firecracker_binary.exists() {
            return Err(VmError::FirecrackerBinaryError(
                "Firecracker binary not found".to_string(),
            ));
        }

        // Check if kernel exists
        if !config.kernel_image_path.exists() {
            return Err(VmError::FileNotFound(config.kernel_image_path));
        }

        // Check if rootfs exists
        if !config.rootfs_path.exists() {
            return Err(VmError::FileNotFound(config.rootfs_path));
        }

        Ok(())
    }
}

impl Drop for FirecrackerBackend {
    fn drop(&mut self) {
        // Kill all running VMs on drop
        let mut processes = self.processes.write();
        for (sandbox_id, mut process) in processes.drain() {
            warn!("Killing orphaned VM {} on backend drop", sandbox_id);
            // We can't do async operations in drop, so just try to kill
            #[cfg(target_os = "linux")]
            {
                use nix::sys::signal::{kill, Signal};
                use nix::unistd::Pid;

                let pid = Pid::from_raw(process.instance.vm_pid as i32);
                let _ = kill(pid, Signal::SIGKILL);
            }

            #[cfg(not(target_os = "linux"))]
            {
                // On non-Linux, we can't do much here
                let _ = process.child.start_kill();
            }
        }
    }
}

/// Builder for FirecrackerBackend.
pub struct FirecrackerBackendBuilder {
    kernel_image_path: PathBuf,
    rootfs_path: PathBuf,
    firecracker_binary: PathBuf,
    state_base_dir: PathBuf,
    jailer_binary: Option<PathBuf>,
    default_memory_mb: u32,
    default_vcpu_count: u32,
    agent_ready_timeout: Duration,
    agent_connect_retries: u32,
}

impl FirecrackerBackendBuilder {
    /// Create a new backend builder.
    pub fn new(
        kernel_image_path: PathBuf,
        rootfs_path: PathBuf,
        firecracker_binary: PathBuf,
        state_base_dir: PathBuf,
    ) -> Self {
        Self {
            kernel_image_path,
            rootfs_path,
            firecracker_binary,
            state_base_dir,
            jailer_binary: None,
            default_memory_mb: 128,
            default_vcpu_count: 1,
            agent_ready_timeout: Duration::from_secs(30),
            agent_connect_retries: 10,
        }
    }

    /// Set jailer binary path.
    pub fn jailer(mut self, path: PathBuf) -> Self {
        self.jailer_binary = Some(path);
        self
    }

    /// Set default memory.
    pub fn default_memory_mb(mut self, mb: u32) -> Self {
        self.default_memory_mb = mb;
        self
    }

    /// Set default vCPU count.
    pub fn default_vcpu_count(mut self, count: u32) -> Self {
        self.default_vcpu_count = count;
        self
    }

    /// Set agent ready timeout.
    pub fn agent_ready_timeout(mut self, timeout: Duration) -> Self {
        self.agent_ready_timeout = timeout;
        self
    }

    /// Set agent connect retries.
    pub fn agent_connect_retries(mut self, retries: u32) -> Self {
        self.agent_connect_retries = retries;
        self
    }

    /// Build the backend.
    pub fn build(self) -> FirecrackerBackend {
        let mut config_builder = VmConfigBuilder::new(
            self.kernel_image_path,
            self.rootfs_path,
            self.firecracker_binary,
            self.state_base_dir,
        )
        .default_memory_mb(self.default_memory_mb)
        .default_vcpu_count(self.default_vcpu_count);

        if let Some(jailer) = self.jailer_binary {
            config_builder = config_builder.jailer(jailer);
        }

        FirecrackerBackend::with_timeouts(
            config_builder,
            self.agent_ready_timeout,
            self.agent_connect_retries,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_builder() -> FirecrackerBackendBuilder {
        FirecrackerBackendBuilder::new(
            PathBuf::from("/tmp/vmlinux"),
            PathBuf::from("/tmp/rootfs.ext4"),
            PathBuf::from("/usr/bin/firecracker"),
            PathBuf::from("/var/lib/sandbox"),
        )
    }

    #[test]
    fn test_backend_builder() {
        let backend = test_builder()
            .default_memory_mb(256)
            .default_vcpu_count(2)
            .agent_ready_timeout(Duration::from_secs(60))
            .build();

        // Backend created successfully
        assert_eq!(backend.agent_connect_retries, 10);
    }

    #[test]
    fn test_cid_allocation() {
        let backend = test_builder().build();

        let cid1 = backend.allocate_cid();
        let cid2 = backend.allocate_cid();
        let cid3 = backend.allocate_cid();

        assert_eq!(cid1, 3);
        assert_eq!(cid2, 4);
        assert_eq!(cid3, 5);
    }

    #[test]
    fn test_create_config() {
        let backend = test_builder().default_memory_mb(256).build();
        let limits = ResourceLimits::new(512, 2.0, 30_000);
        let config = backend.create_config(SandboxId::new(), &limits);

        assert_eq!(config.memory_mb, 512);
        assert_eq!(config.vcpu_count, 2);
        assert!(config.vsock_cid >= 3);
    }
}
