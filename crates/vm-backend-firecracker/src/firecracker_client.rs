//! HTTP client for communicating with Firecracker's REST API over Unix domain socket.
//!
//! Note: This module is only functional on Unix systems. On other platforms,
//! the client methods will return platform not supported errors.

use crate::error::{VmError, VmResult};
use serde::{de::DeserializeOwned, Serialize};
use std::path::Path;
use tracing::debug;

#[cfg(unix)]
use http_body_util::{BodyExt, Full};
#[cfg(unix)]
use hyper::body::Bytes;
#[cfg(unix)]
use hyper::{Method, Request, StatusCode};
#[cfg(unix)]
use hyper_util::rt::TokioIo;
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(unix)]
use tracing::{error, trace};

/// Client for Firecracker's REST API.
#[derive(Debug, Clone)]
pub struct FirecrackerClient {
    socket_path: String,
}

impl FirecrackerClient {
    /// Create a new client for the given socket path.
    pub fn new(socket_path: impl AsRef<Path>) -> Self {
        Self {
            socket_path: socket_path.as_ref().to_string_lossy().to_string(),
        }
    }

    /// Make an HTTP request to Firecracker.
    #[cfg(unix)]
    async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<String>,
    ) -> VmResult<Option<T>> {
        let stream = UnixStream::connect(&self.socket_path)
            .await
            .map_err(|e| VmError::api_error(format!("Failed to connect to socket: {}", e)))?;

        let io = TokioIo::new(stream);

        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| VmError::api_error(format!("HTTP handshake failed: {}", e)))?;

        // Spawn connection handler
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                error!("Connection error: {}", e);
            }
        });

        let body_bytes = body.map(Bytes::from).unwrap_or_default();
        let req = Request::builder()
            .method(method.clone())
            .uri(format!("http://localhost{}", path))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .body(Full::new(body_bytes))
            .map_err(|e| VmError::api_error(format!("Failed to build request: {}", e)))?;

        trace!("Firecracker request: {} {}", method, path);

        let response = sender
            .send_request(req)
            .await
            .map_err(|e| VmError::api_error(format!("Request failed: {}", e)))?;

        let status = response.status();
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|e| VmError::api_error(format!("Failed to read response: {}", e)))?
            .to_bytes();

        trace!("Firecracker response: {} ({} bytes)", status, body.len());

        if !status.is_success() {
            let error_msg = String::from_utf8_lossy(&body);
            return Err(VmError::api_error(format!(
                "Firecracker API error ({}): {}",
                status, error_msg
            )));
        }

        if body.is_empty() || status == StatusCode::NO_CONTENT {
            return Ok(None);
        }

        let result: T = serde_json::from_slice(&body)?;
        Ok(Some(result))
    }

    #[cfg(not(unix))]
    async fn request<T: DeserializeOwned>(
        &self,
        _method: &str,
        _path: &str,
        _body: Option<String>,
    ) -> VmResult<Option<T>> {
        Err(VmError::PlatformNotSupported(
            "Unix domain sockets are not supported on this platform".to_string(),
        ))
    }

    /// PUT request (used for configuration).
    #[cfg(unix)]
    pub async fn put<T: Serialize>(&self, path: &str, body: &T) -> VmResult<()> {
        let body_json = serde_json::to_string(body)?;
        debug!("PUT {} with body: {}", path, body_json);
        let _: Option<serde_json::Value> = self.request(Method::PUT, path, Some(body_json)).await?;
        Ok(())
    }

    #[cfg(not(unix))]
    pub async fn put<T: Serialize>(&self, path: &str, _body: &T) -> VmResult<()> {
        debug!("PUT {} (not supported on this platform)", path);
        Err(VmError::PlatformNotSupported(
            "Unix domain sockets are not supported on this platform".to_string(),
        ))
    }

    /// PATCH request.
    #[cfg(unix)]
    pub async fn patch<T: Serialize>(&self, path: &str, body: &T) -> VmResult<()> {
        let body_json = serde_json::to_string(body)?;
        debug!("PATCH {} with body: {}", path, body_json);
        let _: Option<serde_json::Value> =
            self.request(Method::PATCH, path, Some(body_json)).await?;
        Ok(())
    }

    #[cfg(not(unix))]
    pub async fn patch<T: Serialize>(&self, path: &str, _body: &T) -> VmResult<()> {
        debug!("PATCH {} (not supported on this platform)", path);
        Err(VmError::PlatformNotSupported(
            "Unix domain sockets are not supported on this platform".to_string(),
        ))
    }

    /// GET request.
    #[cfg(unix)]
    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> VmResult<T> {
        debug!("GET {}", path);
        let result: Option<T> = self.request(Method::GET, path, None).await?;
        result.ok_or_else(|| VmError::api_error("Empty response from GET request"))
    }

    #[cfg(not(unix))]
    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> VmResult<T> {
        debug!("GET {} (not supported on this platform)", path);
        Err(VmError::PlatformNotSupported(
            "Unix domain sockets are not supported on this platform".to_string(),
        ))
    }

    /// Configure machine settings.
    pub async fn configure_machine(&self, config: &MachineConfig) -> VmResult<()> {
        self.put("/machine-config", config).await
    }

    /// Configure boot source.
    pub async fn configure_boot_source(&self, config: &BootSource) -> VmResult<()> {
        self.put("/boot-source", config).await
    }

    /// Configure a drive.
    pub async fn configure_drive(&self, drive_id: &str, config: &Drive) -> VmResult<()> {
        self.put(&format!("/drives/{}", drive_id), config).await
    }

    /// Configure VSOCK device.
    pub async fn configure_vsock(&self, vsock_id: &str, config: &Vsock) -> VmResult<()> {
        self.put(&format!("/vsock/{}", vsock_id), config).await
    }

    /// Start the VM instance.
    pub async fn start_instance(&self) -> VmResult<()> {
        self.put(
            "/actions",
            &InstanceAction {
                action_type: "InstanceStart".to_string(),
            },
        )
        .await
    }

    /// Stop the VM instance.
    pub async fn stop_instance(&self) -> VmResult<()> {
        self.put(
            "/actions",
            &InstanceAction {
                action_type: "SendCtrlAltDel".to_string(),
            },
        )
        .await
    }

    /// Get instance info.
    pub async fn get_instance_info(&self) -> VmResult<InstanceInfo> {
        self.get("/").await
    }

    /// Check if the API is responding.
    pub async fn health_check(&self) -> VmResult<()> {
        let _: InstanceInfo = self.get("/").await?;
        Ok(())
    }
}

// ============================================================================
// Firecracker API Types
// ============================================================================

/// Machine configuration for Firecracker.
#[derive(Debug, Clone, Serialize)]
pub struct MachineConfig {
    pub vcpu_count: u32,
    pub mem_size_mib: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smt: Option<bool>,
}

/// Boot source configuration.
#[derive(Debug, Clone, Serialize)]
pub struct BootSource {
    pub kernel_image_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boot_args: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initrd_path: Option<String>,
}

/// Drive configuration.
#[derive(Debug, Clone, Serialize)]
pub struct Drive {
    pub drive_id: String,
    pub path_on_host: String,
    pub is_root_device: bool,
    pub is_read_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partuuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limiter: Option<RateLimiter>,
}

/// VSOCK configuration.
#[derive(Debug, Clone, Serialize)]
pub struct Vsock {
    pub guest_cid: u32,
    pub uds_path: String,
}

/// Rate limiter configuration.
#[derive(Debug, Clone, Serialize)]
pub struct RateLimiter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bandwidth: Option<TokenBucket>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ops: Option<TokenBucket>,
}

/// Token bucket for rate limiting.
#[derive(Debug, Clone, Serialize)]
pub struct TokenBucket {
    pub size: u64,
    pub one_time_burst: Option<u64>,
    pub refill_time: u64,
}

/// Instance action.
#[derive(Debug, Clone, Serialize)]
pub struct InstanceAction {
    pub action_type: String,
}

/// Instance info response.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct InstanceInfo {
    pub id: String,
    pub state: String,
    pub vmm_version: String,
    #[serde(default)]
    pub app_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_machine_config_serialization() {
        let config = MachineConfig {
            vcpu_count: 2,
            mem_size_mib: 256,
            smt: None,
        };

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"vcpu_count\":2"));
        assert!(json.contains("\"mem_size_mib\":256"));
        assert!(!json.contains("smt")); // Should be skipped
    }

    #[test]
    fn test_boot_source_serialization() {
        let config = BootSource {
            kernel_image_path: "/path/to/vmlinux".to_string(),
            boot_args: Some("console=ttyS0".to_string()),
            initrd_path: None,
        };

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("kernel_image_path"));
        assert!(json.contains("boot_args"));
        assert!(!json.contains("initrd_path")); // Should be skipped
    }

    #[test]
    fn test_drive_serialization() {
        let drive = Drive {
            drive_id: "rootfs".to_string(),
            path_on_host: "/path/to/rootfs.ext4".to_string(),
            is_root_device: true,
            is_read_only: false,
            partuuid: None,
            rate_limiter: None,
        };

        let json = serde_json::to_string(&drive).unwrap();
        assert!(json.contains("\"drive_id\":\"rootfs\""));
        assert!(json.contains("\"is_root_device\":true"));
    }

    #[test]
    fn test_vsock_serialization() {
        let vsock = Vsock {
            guest_cid: 3,
            uds_path: "/tmp/vsock.sock".to_string(),
        };

        let json = serde_json::to_string(&vsock).unwrap();
        assert!(json.contains("\"guest_cid\":3"));
        assert!(json.contains("\"uds_path\":\"/tmp/vsock.sock\""));
    }
}
