//! Configuration management for the orchestrator.
//!
//! Configuration is loaded from:
//! 1. Default values
//! 2. Configuration file (sandbox-orchestrator.toml)
//! 3. Environment variables (SANDBOX_*)

use figment::{
    providers::{Env, Format, Serialized, Toml},
    Figment,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Main application configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// HTTP server configuration.
    #[serde(default)]
    pub http: HttpConfig,

    /// Database configuration.
    #[serde(default)]
    pub db: DatabaseConfig,

    /// File paths configuration.
    #[serde(default)]
    pub paths: PathsConfig,

    /// Default resource limits.
    #[serde(default)]
    pub limits: LimitsConfig,

    /// Tenant configuration.
    #[serde(default)]
    pub tenant: TenantConfig,

    /// Logging configuration.
    #[serde(default)]
    pub logging: LoggingConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            http: HttpConfig::default(),
            db: DatabaseConfig::default(),
            paths: PathsConfig::default(),
            limits: LimitsConfig::default(),
            tenant: TenantConfig::default(),
            logging: LoggingConfig::default(),
        }
    }
}

impl Config {
    /// Load configuration from all sources.
    pub fn load() -> Result<Self, figment::Error> {
        Self::load_from_file(None)
    }

    /// Load configuration with a specific config file path.
    pub fn load_from_file(path: Option<&str>) -> Result<Self, figment::Error> {
        let mut figment = Figment::from(Serialized::defaults(Config::default()));

        // Try to load from config file
        let config_paths = if let Some(p) = path {
            vec![PathBuf::from(p)]
        } else {
            vec![
                PathBuf::from("sandbox-orchestrator.toml"),
                PathBuf::from("/etc/sandbox-orchestrator/config.toml"),
                dirs::config_dir()
                    .map(|d| d.join("sandbox-orchestrator/config.toml"))
                    .unwrap_or_default(),
            ]
        };

        for config_path in config_paths {
            if config_path.exists() {
                figment = figment.merge(Toml::file(&config_path));
                tracing::info!("Loaded config from {:?}", config_path);
                break;
            }
        }

        // Merge environment variables with SANDBOX_ prefix
        figment = figment.merge(Env::prefixed("SANDBOX_").split("__"));

        figment.extract()
    }

    /// Validate the configuration.
    pub fn validate(&self) -> Result<(), String> {
        // Validate HTTP config
        if self.http.port == 0 {
            return Err("HTTP port cannot be 0".to_string());
        }

        // Validate database config
        if self.db.url.is_empty() {
            return Err("Database URL cannot be empty".to_string());
        }

        // Validate paths
        if self.paths.firecracker_binary.as_os_str().is_empty() {
            return Err("Firecracker binary path cannot be empty".to_string());
        }

        // Validate limits
        if self.limits.default_memory_mb < 64 {
            return Err("Default memory must be at least 64 MB".to_string());
        }

        if self.limits.default_timeout_ms < 1000 {
            return Err("Default timeout must be at least 1000 ms".to_string());
        }

        // Validate tenant config
        if self.tenant.max_sandboxes == 0 {
            return Err("Max sandboxes per tenant cannot be 0".to_string());
        }

        Ok(())
    }
}

/// HTTP server configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpConfig {
    /// Bind address.
    #[serde(default = "default_bind")]
    pub bind: String,

    /// Port number.
    #[serde(default = "default_port")]
    pub port: u16,

    /// Request timeout in seconds.
    #[serde(default = "default_request_timeout")]
    pub request_timeout_secs: u64,

    /// Enable CORS.
    #[serde(default = "default_true")]
    pub cors_enabled: bool,

    /// Allowed CORS origins (empty = allow all).
    #[serde(default)]
    pub cors_origins: Vec<String>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            port: default_port(),
            request_timeout_secs: default_request_timeout(),
            cors_enabled: true,
            cors_origins: vec![],
        }
    }
}

impl HttpConfig {
    /// Get the socket address string.
    pub fn address(&self) -> String {
        format!("{}:{}", self.bind, self.port)
    }
}

/// Database configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    /// Database URL (SQLite or PostgreSQL).
    #[serde(default = "default_db_url")]
    pub url: String,

    /// Maximum number of connections in the pool.
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,

    /// Minimum number of connections in the pool.
    #[serde(default = "default_min_connections")]
    pub min_connections: u32,

    /// Connection timeout in seconds.
    #[serde(default = "default_connect_timeout")]
    pub connect_timeout_secs: u64,

    /// Run migrations on startup.
    #[serde(default = "default_true")]
    pub run_migrations: bool,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            url: default_db_url(),
            max_connections: default_max_connections(),
            min_connections: default_min_connections(),
            connect_timeout_secs: default_connect_timeout(),
            run_migrations: true,
        }
    }
}

/// File paths configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathsConfig {
    /// Path to Firecracker binary.
    #[serde(default = "default_firecracker_binary")]
    pub firecracker_binary: PathBuf,

    /// Path to jailer binary (optional).
    #[serde(default)]
    pub jailer_binary: Option<PathBuf>,

    /// Path to kernel image (vmlinux).
    #[serde(default = "default_kernel_image")]
    pub kernel_image: PathBuf,

    /// Path to root filesystem image.
    #[serde(default = "default_rootfs_image")]
    pub rootfs_image: PathBuf,

    /// Base directory for VM state files.
    #[serde(default = "default_vm_state_dir")]
    pub vm_state_base_dir: PathBuf,
}

impl Default for PathsConfig {
    fn default() -> Self {
        Self {
            firecracker_binary: default_firecracker_binary(),
            jailer_binary: None,
            kernel_image: default_kernel_image(),
            rootfs_image: default_rootfs_image(),
            vm_state_base_dir: default_vm_state_dir(),
        }
    }
}

/// Default resource limits configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LimitsConfig {
    /// Default memory in MB.
    #[serde(default = "default_memory_mb")]
    pub default_memory_mb: u32,

    /// Maximum memory in MB.
    #[serde(default = "max_memory_mb")]
    pub max_memory_mb: u32,

    /// Default CPU cores.
    #[serde(default = "default_cpu")]
    pub default_cpu: f32,

    /// Maximum CPU cores.
    #[serde(default = "max_cpu")]
    pub max_cpu: f32,

    /// Default timeout in milliseconds.
    #[serde(default = "default_timeout_ms")]
    pub default_timeout_ms: u64,

    /// Maximum timeout in milliseconds.
    #[serde(default = "max_timeout_ms")]
    pub max_timeout_ms: u64,

    /// Sandbox idle timeout in seconds.
    #[serde(default = "default_idle_timeout")]
    pub sandbox_idle_timeout_secs: u64,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            default_memory_mb: default_memory_mb(),
            max_memory_mb: max_memory_mb(),
            default_cpu: default_cpu(),
            max_cpu: max_cpu(),
            default_timeout_ms: default_timeout_ms(),
            max_timeout_ms: max_timeout_ms(),
            sandbox_idle_timeout_secs: default_idle_timeout(),
        }
    }
}

/// Tenant configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantConfig {
    /// Maximum sandboxes per tenant.
    #[serde(default = "default_max_sandboxes")]
    pub max_sandboxes: u32,

    /// Maximum concurrent jobs per tenant.
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: u32,

    /// Default API rate limit (requests per minute).
    #[serde(default = "default_rate_limit")]
    pub default_rate_limit: u32,
}

impl Default for TenantConfig {
    fn default() -> Self {
        Self {
            max_sandboxes: default_max_sandboxes(),
            max_concurrency: default_max_concurrency(),
            default_rate_limit: default_rate_limit(),
        }
    }
}

/// Logging configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Log level (trace, debug, info, warn, error).
    #[serde(default = "default_log_level")]
    pub level: String,

    /// Log format (json, pretty).
    #[serde(default = "default_log_format")]
    pub format: String,

    /// Include timestamps in logs.
    #[serde(default = "default_true")]
    pub timestamps: bool,

    /// Include file/line in logs.
    #[serde(default)]
    pub file_line: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            format: default_log_format(),
            timestamps: true,
            file_line: false,
        }
    }
}

// Default value functions
fn default_bind() -> String {
    "0.0.0.0".to_string()
}

fn default_port() -> u16 {
    8080
}

fn default_request_timeout() -> u64 {
    300 // 5 minutes
}

fn default_db_url() -> String {
    "sqlite:sandbox-orchestrator.db?mode=rwc".to_string()
}

fn default_max_connections() -> u32 {
    10
}

fn default_min_connections() -> u32 {
    1
}

fn default_connect_timeout() -> u64 {
    30
}

fn default_firecracker_binary() -> PathBuf {
    PathBuf::from("/usr/bin/firecracker")
}

fn default_kernel_image() -> PathBuf {
    PathBuf::from("/var/lib/sandbox-orchestrator/vmlinux")
}

fn default_rootfs_image() -> PathBuf {
    PathBuf::from("/var/lib/sandbox-orchestrator/rootfs.ext4")
}

fn default_vm_state_dir() -> PathBuf {
    PathBuf::from("/var/lib/sandbox-orchestrator/vms")
}

fn default_memory_mb() -> u32 {
    128
}

fn max_memory_mb() -> u32 {
    2048
}

fn default_cpu() -> f32 {
    1.0
}

fn max_cpu() -> f32 {
    4.0
}

fn default_timeout_ms() -> u64 {
    30_000 // 30 seconds
}

fn max_timeout_ms() -> u64 {
    300_000 // 5 minutes
}

fn default_idle_timeout() -> u64 {
    300 // 5 minutes
}

fn default_max_sandboxes() -> u32 {
    10
}

fn default_max_concurrency() -> u32 {
    5
}

fn default_rate_limit() -> u32 {
    100
}

fn default_log_level() -> String {
    "info".to_string()
}

fn default_log_format() -> String {
    "pretty".to_string()
}

fn default_true() -> bool {
    true
}

/// Helper to get config dir.
mod dirs {
    use std::path::PathBuf;

    pub fn config_dir() -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            std::env::var("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .ok()
                .or_else(|| {
                    std::env::var("HOME")
                        .map(|h| PathBuf::from(h).join(".config"))
                        .ok()
                })
        }

        #[cfg(not(target_os = "linux"))]
        {
            std::env::var("APPDATA").map(PathBuf::from).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.http.port, 8080);
        assert_eq!(config.limits.default_memory_mb, 128);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_http_address() {
        let config = HttpConfig::default();
        assert_eq!(config.address(), "0.0.0.0:8080");
    }

    #[test]
    fn test_config_validation() {
        let mut config = Config::default();

        // Valid config
        assert!(config.validate().is_ok());

        // Invalid port
        config.http.port = 0;
        assert!(config.validate().is_err());
        config.http.port = 8080;

        // Invalid DB URL
        config.db.url = String::new();
        assert!(config.validate().is_err());
        config.db.url = default_db_url();

        // Invalid memory
        config.limits.default_memory_mb = 32;
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_config_serialization() {
        let config = Config::default();
        let json = serde_json::to_string(&config).unwrap();
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.http.port, config.http.port);
    }
}
