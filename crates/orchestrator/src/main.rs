//! Sandbox Orchestrator - Main entry point.
//!
//! This is the main HTTP/WebSocket API server for the sandbox orchestrator.
//! It manages Firecracker micro-VMs for executing untrusted code safely.

mod auth;
mod config;
mod db;
mod error;
mod http_api;
mod job_runner;
mod models;
mod scheduler;
mod telemetry;
mod vm_manager;
mod ws_api;

use crate::auth::{auth_middleware, AuthState};
use crate::config::Config;
use crate::db::{init_pool, run_migrations};
use crate::http_api::AppState;
use crate::job_runner::{idle_sandbox_cleanup_task, sandbox_health_check_task, JobRunner, JobRunnerConfig};
use crate::scheduler::{Scheduler, SchedulerConfig};
use crate::telemetry::{http_trace_layer, init_telemetry};
use crate::vm_manager::VmManager;
use crate::ws_api::WsState;

use axum::{
    middleware,
    routing::{delete, get, post},
    Router,
};
use clap::Parser;
use sandbox_types::ResourceLimits;
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};
use tracing::{error, info};

/// Command line arguments.
#[derive(Parser, Debug)]
#[command(name = "sandbox-orchestrator")]
#[command(about = "Sandbox orchestrator for executing untrusted code in Firecracker micro-VMs")]
#[command(version)]
struct Args {
    /// Path to configuration file.
    #[arg(short, long, env = "SANDBOX_CONFIG")]
    config: Option<String>,

    /// Bind address.
    #[arg(long, env = "SANDBOX_HTTP__BIND")]
    bind: Option<String>,

    /// Port number.
    #[arg(short, long, env = "SANDBOX_HTTP__PORT")]
    port: Option<u16>,

    /// Log level (trace, debug, info, warn, error).
    #[arg(long, env = "SANDBOX_LOGGING__LEVEL")]
    log_level: Option<String>,

    /// Create a test tenant with API key.
    #[arg(long)]
    create_test_tenant: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Parse command line arguments
    let args = Args::parse();

    // Load configuration
    let mut config = Config::load_from_file(args.config.as_deref())?;

    // Override with command line arguments
    if let Some(bind) = args.bind {
        config.http.bind = bind;
    }
    if let Some(port) = args.port {
        config.http.port = port;
    }
    if let Some(level) = args.log_level {
        config.logging.level = level;
    }

    // Validate configuration
    config.validate().map_err(|e| anyhow::anyhow!(e))?;

    // Initialize telemetry
    init_telemetry(&config.logging);

    info!("Starting Sandbox Orchestrator v{}", env!("CARGO_PKG_VERSION"));
    info!("Configuration loaded");

    // Initialize database
    let db = Arc::new(init_pool(&config.db).await?);

    if config.db.run_migrations {
        run_migrations(&db).await?;
    }

    // Create test tenant if requested
    if args.create_test_tenant {
        create_test_tenant(&db).await?;
    }

    // Initialize VM manager
    let default_limits = ResourceLimits {
        memory_mb: config.limits.default_memory_mb,
        cpu_cores: config.limits.default_cpu,
        timeout_ms: config.limits.default_timeout_ms,
    };

    let vm_manager = Arc::new(VmManager::new(
        db.clone(),
        config.paths.clone(),
        default_limits.clone(),
    ));

    // Initialize scheduler
    let scheduler_config = SchedulerConfig {
        max_sandboxes_per_tenant: config.tenant.max_sandboxes,
        max_concurrency_per_tenant: config.tenant.max_concurrency,
        default_limits: default_limits.clone(),
    };

    let (scheduler, job_rx) = Scheduler::new(db.clone(), vm_manager.clone(), scheduler_config);
    let scheduler = Arc::new(scheduler);

    // Start job runner
    let job_runner = JobRunner::new(
        db.clone(),
        vm_manager.clone(),
        scheduler.clone(),
        JobRunnerConfig::default(),
    );
    tokio::spawn(job_runner.run(job_rx));

    // Start background tasks
    let vm_manager_cleanup = vm_manager.clone();
    tokio::spawn(idle_sandbox_cleanup_task(
        vm_manager_cleanup,
        config.limits.sandbox_idle_timeout_secs,
        60, // Check every minute
    ));

    let db_health = db.clone();
    let vm_manager_health = vm_manager.clone();
    tokio::spawn(sandbox_health_check_task(db_health, vm_manager_health, 30));

    // Build application state
    let app_state = AppState {
        db: db.clone(),
        vm_manager: vm_manager.clone(),
        scheduler: scheduler.clone(),
    };

    let auth_state = AuthState { db: db.clone() };

    let ws_state = WsState {
        db: db.clone(),
        scheduler: scheduler.clone(),
    };

    // Build CORS layer
    let cors = if config.http.cors_enabled {
        if config.http.cors_origins.is_empty() {
            CorsLayer::permissive()
        } else {
            CorsLayer::new()
                .allow_origin(Any) // In production, use specific origins
                .allow_methods(Any)
                .allow_headers(Any)
        }
    } else {
        CorsLayer::new()
    };

    // Build WebSocket routes with WsState
    let ws_routes = Router::new()
        .route("/jobs/:job_id/logs/ws", get(ws_api::job_logs_ws))
        .route("/ws", get(ws_api::jobs_ws))
        .layer(middleware::from_fn_with_state(auth_state.clone(), auth_middleware))
        .with_state(ws_state);

    // Build HTTP API routes with AppState
    let api_routes = Router::new()
        // Sandboxes
        .route("/sandboxes", post(http_api::create_sandbox))
        .route("/sandboxes", get(http_api::list_sandboxes))
        .route("/sandboxes/:sandbox_id", get(http_api::get_sandbox))
        .route("/sandboxes/:sandbox_id", delete(http_api::delete_sandbox))
        // Jobs
        .route("/jobs", post(http_api::submit_job))
        .route("/jobs", get(http_api::list_jobs))
        .route("/jobs/:job_id", get(http_api::get_job))
        .route("/jobs/:job_id/cancel", post(http_api::cancel_job))
        // Synchronous execution
        .route("/execute", post(http_api::execute_code))
        // Admin endpoints
        .route("/stats", get(http_api::get_stats))
        .layer(middleware::from_fn_with_state(auth_state.clone(), auth_middleware))
        .with_state(app_state.clone());

    // Build router
    let app = Router::new()
        // Health check (no auth)
        .route("/health", get(http_api::health_check))
        // Merge WebSocket routes under /v1
        .nest("/v1", ws_routes)
        // Merge HTTP API routes under /v1
        .nest("/v1", api_routes)
        .with_state(app_state)
        .layer(http_trace_layer())
        .layer(cors);

    // Start server
    let addr: SocketAddr = config.http.address().parse()?;
    info!("Starting HTTP server on {}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;

    // Handle graceful shutdown
    let shutdown_signal = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install CTRL+C signal handler");
        info!("Received shutdown signal");
    };

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal)
        .await?;

    // Cleanup
    info!("Shutting down VMs...");
    if let Err(e) = vm_manager.shutdown_all().await {
        error!("Error during VM shutdown: {}", e);
    }

    info!("Sandbox Orchestrator stopped");
    Ok(())
}

/// Create a test tenant for development.
async fn create_test_tenant(db: &db::DbPool) -> anyhow::Result<()> {
    use crate::auth::{generate_api_key, hash_api_key};
    use crate::db::TenantRepo;
    use crate::models::CreateTenant;

    let tenant_repo = TenantRepo::new(db);

    // Check if test tenant already exists
    let test_hash = hash_api_key("sk_test_development_key_12345");
    if tenant_repo.find_by_api_key_hash(&test_hash).await?.is_some() {
        info!("Test tenant already exists");
        return Ok(());
    }

    // Create test tenant
    let api_key = "sk_test_development_key_12345";
    let api_key_hash = hash_api_key(api_key);

    let tenant = tenant_repo
        .create(CreateTenant {
            name: "Test Tenant".to_string(),
            api_key_hash,
            max_sandboxes: 10,
            max_concurrency: 5,
            rate_limit: 100,
        })
        .await?;

    info!("Created test tenant: {}", tenant.id);
    info!("Test API key: {}", api_key);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_args_parsing() {
        let args = Args::parse_from(["test", "--port", "9000"]);
        assert_eq!(args.port, Some(9000));
    }
}
