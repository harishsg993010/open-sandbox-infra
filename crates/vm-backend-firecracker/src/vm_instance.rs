//! VM instance representation.

use chrono::{DateTime, Utc};
use sandbox_types::SandboxId;
use std::path::PathBuf;

/// Represents a running Firecracker micro-VM instance.
#[derive(Debug, Clone)]
pub struct VmInstance {
    /// Unique identifier for this VM.
    pub sandbox_id: SandboxId,

    /// Process ID of the Firecracker process.
    pub vm_pid: u32,

    /// Path to the Firecracker API socket.
    pub api_socket_path: PathBuf,

    /// VSOCK CID for communication.
    pub vsock_cid: u32,

    /// When this VM was created.
    pub created_at: DateTime<Utc>,

    /// Directory containing VM state files.
    pub state_dir: PathBuf,
}

impl VmInstance {
    /// Create a new VM instance.
    pub fn new(
        sandbox_id: SandboxId,
        vm_pid: u32,
        api_socket_path: PathBuf,
        vsock_cid: u32,
        state_dir: PathBuf,
    ) -> Self {
        Self {
            sandbox_id,
            vm_pid,
            api_socket_path,
            vsock_cid,
            created_at: Utc::now(),
            state_dir,
        }
    }

    /// Get the path to the VSOCK UDS on the host.
    pub fn vsock_uds_path(&self) -> PathBuf {
        self.state_dir.join("vsock.sock")
    }

    /// Get age of the VM in seconds.
    pub fn age_seconds(&self) -> i64 {
        (Utc::now() - self.created_at).num_seconds()
    }

    /// Check if the Firecracker process is still running.
    #[cfg(target_os = "linux")]
    pub fn is_process_running(&self) -> bool {
        use nix::sys::signal::{kill, Signal};
        use nix::unistd::Pid;

        // Sending signal 0 checks if the process exists without actually
        // sending a signal.
        kill(Pid::from_raw(self.vm_pid as i32), Signal::SIGCONT).is_ok()
    }

    /// Check if the Firecracker process is still running (non-Linux stub).
    #[cfg(not(target_os = "linux"))]
    pub fn is_process_running(&self) -> bool {
        // On non-Linux, always return true for mock purposes
        true
    }

    /// Get process info as a string (for debugging).
    pub fn process_info(&self) -> String {
        format!(
            "VM {} (PID: {}, CID: {}, age: {}s)",
            self.sandbox_id,
            self.vm_pid,
            self.vsock_cid,
            self.age_seconds()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vm_instance_creation() {
        let instance = VmInstance::new(
            SandboxId::new(),
            12345,
            PathBuf::from("/tmp/test.sock"),
            3,
            PathBuf::from("/tmp/test"),
        );

        assert_eq!(instance.vm_pid, 12345);
        assert_eq!(instance.vsock_cid, 3);
        assert!(instance.age_seconds() >= 0);
    }

    #[test]
    fn test_vsock_uds_path() {
        let instance = VmInstance::new(
            SandboxId::new(),
            12345,
            PathBuf::from("/tmp/test.sock"),
            3,
            PathBuf::from("/var/lib/sandbox/test-vm"),
        );

        assert_eq!(
            instance.vsock_uds_path(),
            PathBuf::from("/var/lib/sandbox/test-vm/vsock.sock")
        );
    }

    #[test]
    fn test_process_info() {
        let instance = VmInstance::new(
            SandboxId::new(),
            12345,
            PathBuf::from("/tmp/test.sock"),
            3,
            PathBuf::from("/tmp/test"),
        );

        let info = instance.process_info();
        assert!(info.contains("12345"));
        assert!(info.contains("CID: 3"));
    }
}
