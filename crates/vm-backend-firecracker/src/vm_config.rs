//! VM configuration types.

use sandbox_types::SandboxId;
use std::collections::HashMap;
use std::path::PathBuf;

/// Configuration for spawning a Firecracker micro-VM.
#[derive(Debug, Clone)]
pub struct VmConfig {
    /// Unique identifier for this VM.
    pub vm_id: SandboxId,

    /// Memory in megabytes.
    pub memory_mb: u32,

    /// Number of virtual CPUs.
    pub vcpu_count: u32,

    /// Path to the Linux kernel image (vmlinux).
    pub kernel_image_path: PathBuf,

    /// Path to the root filesystem image (ext4).
    pub rootfs_path: PathBuf,

    /// Path to the Firecracker binary.
    pub firecracker_binary: PathBuf,

    /// Path to the jailer binary (optional, for production).
    pub jailer_binary: Option<PathBuf>,

    /// Base directory for VM state files.
    pub state_dir: PathBuf,

    /// Path for the Firecracker API socket.
    pub api_socket_path: PathBuf,

    /// VSOCK CID for this VM (must be unique, >= 3).
    pub vsock_cid: u32,

    /// Kernel boot arguments.
    pub boot_args: String,

    /// Environment variables to pass to the VM.
    pub env: HashMap<String, String>,
}

impl VmConfig {
    /// Create a new VM configuration with required fields.
    pub fn new(
        vm_id: SandboxId,
        kernel_image_path: PathBuf,
        rootfs_path: PathBuf,
        firecracker_binary: PathBuf,
        state_base_dir: PathBuf,
        vsock_cid: u32,
    ) -> Self {
        let state_dir = state_base_dir.join(vm_id.to_string());
        let api_socket_path = state_dir.join("firecracker.sock");

        Self {
            vm_id,
            memory_mb: 128,
            vcpu_count: 1,
            kernel_image_path,
            rootfs_path,
            firecracker_binary,
            jailer_binary: None,
            state_dir,
            api_socket_path,
            vsock_cid,
            boot_args: default_boot_args(),
            env: HashMap::new(),
        }
    }

    /// Set memory in megabytes.
    pub fn with_memory_mb(mut self, memory_mb: u32) -> Self {
        self.memory_mb = memory_mb;
        self
    }

    /// Set number of vCPUs.
    pub fn with_vcpu_count(mut self, vcpu_count: u32) -> Self {
        self.vcpu_count = vcpu_count;
        self
    }

    /// Set the jailer binary path.
    pub fn with_jailer(mut self, jailer_binary: PathBuf) -> Self {
        self.jailer_binary = Some(jailer_binary);
        self
    }

    /// Set custom boot arguments.
    pub fn with_boot_args(mut self, boot_args: String) -> Self {
        self.boot_args = boot_args;
        self
    }

    /// Add an environment variable.
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    /// Get the path for the VSOCK UDS (Unix Domain Socket) on the host.
    pub fn vsock_uds_path(&self) -> PathBuf {
        self.state_dir.join("vsock.sock")
    }

    /// Validate the configuration.
    pub fn validate(&self) -> Result<(), String> {
        if self.memory_mb < 64 {
            return Err("Memory must be at least 64 MB".to_string());
        }

        if self.vcpu_count < 1 {
            return Err("vCPU count must be at least 1".to_string());
        }

        if self.vsock_cid < 3 {
            return Err("VSOCK CID must be >= 3 (0, 1, 2 are reserved)".to_string());
        }

        // In production, we'd check if files exist, but during config
        // creation they might not exist yet.

        Ok(())
    }
}

/// Default kernel boot arguments for Firecracker.
pub fn default_boot_args() -> String {
    "console=ttyS0 reboot=k panic=1 pci=off init=/init-wrapper.sh".to_string()
}

/// Builder for creating VM configurations.
#[derive(Debug, Clone)]
pub struct VmConfigBuilder {
    kernel_image_path: PathBuf,
    rootfs_path: PathBuf,
    firecracker_binary: PathBuf,
    state_base_dir: PathBuf,
    jailer_binary: Option<PathBuf>,
    memory_mb: u32,
    vcpu_count: u32,
    boot_args: String,
}

impl VmConfigBuilder {
    /// Create a new configuration builder.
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
            memory_mb: 128,
            vcpu_count: 1,
            boot_args: default_boot_args(),
        }
    }

    /// Set the jailer binary.
    pub fn jailer(mut self, path: PathBuf) -> Self {
        self.jailer_binary = Some(path);
        self
    }

    /// Set default memory.
    pub fn default_memory_mb(mut self, mb: u32) -> Self {
        self.memory_mb = mb;
        self
    }

    /// Set default vCPU count.
    pub fn default_vcpu_count(mut self, count: u32) -> Self {
        self.vcpu_count = count;
        self
    }

    /// Set boot arguments.
    pub fn boot_args(mut self, args: String) -> Self {
        self.boot_args = args;
        self
    }

    /// Build a VM configuration for a specific sandbox.
    pub fn build(&self, vm_id: SandboxId, vsock_cid: u32) -> VmConfig {
        let mut config = VmConfig::new(
            vm_id,
            self.kernel_image_path.clone(),
            self.rootfs_path.clone(),
            self.firecracker_binary.clone(),
            self.state_base_dir.clone(),
            vsock_cid,
        )
        .with_memory_mb(self.memory_mb)
        .with_vcpu_count(self.vcpu_count)
        .with_boot_args(self.boot_args.clone());

        if let Some(ref jailer) = self.jailer_binary {
            config = config.with_jailer(jailer.clone());
        }

        config
    }

    /// Build a VM configuration with custom memory and CPU.
    pub fn build_with_resources(
        &self,
        vm_id: SandboxId,
        vsock_cid: u32,
        memory_mb: u32,
        vcpu_count: u32,
    ) -> VmConfig {
        self.build(vm_id, vsock_cid)
            .with_memory_mb(memory_mb)
            .with_vcpu_count(vcpu_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vm_config_creation() {
        let config = VmConfig::new(
            SandboxId::new(),
            PathBuf::from("/path/to/vmlinux"),
            PathBuf::from("/path/to/rootfs.ext4"),
            PathBuf::from("/usr/bin/firecracker"),
            PathBuf::from("/var/lib/sandbox"),
            3,
        );

        assert_eq!(config.memory_mb, 128);
        assert_eq!(config.vcpu_count, 1);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_vm_config_validation() {
        let mut config = VmConfig::new(
            SandboxId::new(),
            PathBuf::from("/path/to/vmlinux"),
            PathBuf::from("/path/to/rootfs.ext4"),
            PathBuf::from("/usr/bin/firecracker"),
            PathBuf::from("/var/lib/sandbox"),
            3,
        );

        // Valid config
        assert!(config.validate().is_ok());

        // Invalid memory
        config.memory_mb = 32;
        assert!(config.validate().is_err());
        config.memory_mb = 128;

        // Invalid vCPU
        config.vcpu_count = 0;
        assert!(config.validate().is_err());
        config.vcpu_count = 1;

        // Invalid VSOCK CID
        config.vsock_cid = 1;
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_vm_config_builder() {
        let builder = VmConfigBuilder::new(
            PathBuf::from("/path/to/vmlinux"),
            PathBuf::from("/path/to/rootfs.ext4"),
            PathBuf::from("/usr/bin/firecracker"),
            PathBuf::from("/var/lib/sandbox"),
        )
        .default_memory_mb(256)
        .default_vcpu_count(2);

        let config = builder.build(SandboxId::new(), 10);
        assert_eq!(config.memory_mb, 256);
        assert_eq!(config.vcpu_count, 2);
        assert_eq!(config.vsock_cid, 10);
    }
}
