//! Database operations and repository pattern implementation.

use crate::config::DatabaseConfig;
use crate::error::{AppError, AppResult};
use crate::models::{
    CreateJob, CreateSandbox, CreateTenant, JobRow, SandboxRow, TenantRow, UpdateJob, UpdateSandbox,
};
use chrono::Utc;
use sandbox_types::{JobId, JobStatus, Language, SandboxId, SandboxState, TenantId};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Pool, Sqlite};
use std::str::FromStr;
use std::time::Duration;
use tracing::{debug, info};

/// Database pool type.
pub type DbPool = Pool<Sqlite>;

/// Initialize the database connection pool.
pub async fn init_pool(config: &DatabaseConfig) -> AppResult<DbPool> {
    let options = SqliteConnectOptions::from_str(&config.url)
        .map_err(|e| AppError::internal(format!("Invalid database URL: {}", e)))?
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal);

    let pool = SqlitePoolOptions::new()
        .max_connections(config.max_connections)
        .min_connections(config.min_connections)
        .acquire_timeout(Duration::from_secs(config.connect_timeout_secs))
        .connect_with(options)
        .await
        .map_err(|e| AppError::internal(format!("Failed to connect to database: {}", e)))?;

    info!("Database connection pool initialized");
    Ok(pool)
}

/// Run database migrations.
pub async fn run_migrations(pool: &DbPool) -> AppResult<()> {
    info!("Running database migrations...");

    // Create tables
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS tenants (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            api_key_hash TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            max_sandboxes INTEGER NOT NULL DEFAULT 10,
            max_concurrency INTEGER NOT NULL DEFAULT 5,
            rate_limit INTEGER NOT NULL DEFAULT 100,
            is_active INTEGER NOT NULL DEFAULT 1
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS sandboxes (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL,
            state TEXT NOT NULL,
            language TEXT NOT NULL,
            vm_pid INTEGER,
            vsock_cid INTEGER,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            last_job_at TEXT,
            resource_limits TEXT NOT NULL,
            FOREIGN KEY (tenant_id) REFERENCES tenants(id)
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS jobs (
            id TEXT PRIMARY KEY,
            sandbox_id TEXT NOT NULL,
            tenant_id TEXT NOT NULL,
            status TEXT NOT NULL,
            language TEXT NOT NULL,
            code TEXT NOT NULL,
            deps TEXT NOT NULL,
            resource_limits TEXT NOT NULL,
            created_at TEXT NOT NULL,
            started_at TEXT,
            finished_at TEXT,
            exit_code INTEGER,
            stdout TEXT,
            stderr TEXT,
            duration_ms INTEGER,
            FOREIGN KEY (sandbox_id) REFERENCES sandboxes(id),
            FOREIGN KEY (tenant_id) REFERENCES tenants(id)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Create indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_sandboxes_tenant ON sandboxes(tenant_id)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_sandboxes_state ON sandboxes(state)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_jobs_tenant ON jobs(tenant_id)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_jobs_sandbox ON jobs(sandbox_id)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_jobs_status ON jobs(status)")
        .execute(pool)
        .await?;

    info!("Database migrations completed");
    Ok(())
}

/// Repository for tenant operations.
pub struct TenantRepo<'a> {
    pool: &'a DbPool,
}

impl<'a> TenantRepo<'a> {
    pub fn new(pool: &'a DbPool) -> Self {
        Self { pool }
    }

    /// Create a new tenant.
    pub async fn create(&self, tenant: CreateTenant) -> AppResult<TenantRow> {
        let id = TenantId::new();
        let now = Utc::now();

        sqlx::query(
            r#"
            INSERT INTO tenants (id, name, api_key_hash, created_at, max_sandboxes, max_concurrency, rate_limit, is_active)
            VALUES (?, ?, ?, ?, ?, ?, ?, 1)
            "#,
        )
        .bind(id.to_string())
        .bind(&tenant.name)
        .bind(&tenant.api_key_hash)
        .bind(now)
        .bind(tenant.max_sandboxes as i32)
        .bind(tenant.max_concurrency as i32)
        .bind(tenant.rate_limit as i32)
        .execute(self.pool)
        .await?;

        self.find_by_id(&id).await?.ok_or_else(|| {
            AppError::internal("Failed to retrieve created tenant")
        })
    }

    /// Find tenant by ID.
    pub async fn find_by_id(&self, id: &TenantId) -> AppResult<Option<TenantRow>> {
        let row = sqlx::query_as::<_, TenantRow>(
            "SELECT id, name, api_key_hash, created_at, max_sandboxes, max_concurrency, rate_limit, is_active FROM tenants WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// Find tenant by API key hash.
    pub async fn find_by_api_key_hash(&self, hash: &str) -> AppResult<Option<TenantRow>> {
        let row = sqlx::query_as::<_, TenantRow>(
            "SELECT id, name, api_key_hash, created_at, max_sandboxes, max_concurrency, rate_limit, is_active FROM tenants WHERE api_key_hash = ? AND is_active = 1",
        )
        .bind(hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// List all tenants.
    pub async fn list(&self) -> AppResult<Vec<TenantRow>> {
        let rows = sqlx::query_as::<_, TenantRow>(
            "SELECT id, name, api_key_hash, created_at, max_sandboxes, max_concurrency, rate_limit, is_active FROM tenants ORDER BY created_at DESC",
        )
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Update tenant active status.
    pub async fn set_active(&self, id: &TenantId, active: bool) -> AppResult<()> {
        sqlx::query("UPDATE tenants SET is_active = ? WHERE id = ?")
            .bind(active as i32)
            .bind(id.to_string())
            .execute(self.pool)
            .await?;

        Ok(())
    }
}

/// Repository for sandbox operations.
pub struct SandboxRepo<'a> {
    pool: &'a DbPool,
}

impl<'a> SandboxRepo<'a> {
    pub fn new(pool: &'a DbPool) -> Self {
        Self { pool }
    }

    /// Create a new sandbox.
    pub async fn create(&self, sandbox: CreateSandbox) -> AppResult<SandboxRow> {
        let now = Utc::now();
        let limits_json = serde_json::to_string(&sandbox.resource_limits)?;

        sqlx::query(
            r#"
            INSERT INTO sandboxes (id, tenant_id, state, language, created_at, updated_at, resource_limits)
            VALUES (?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(sandbox.sandbox_id.to_string())
        .bind(sandbox.tenant_id.to_string())
        .bind(SandboxState::Creating.as_str())
        .bind(sandbox.language.as_str())
        .bind(now)
        .bind(now)
        .bind(&limits_json)
        .execute(self.pool)
        .await?;

        self.find_by_id(&sandbox.sandbox_id).await?.ok_or_else(|| {
            AppError::internal("Failed to retrieve created sandbox")
        })
    }

    /// Find sandbox by ID.
    pub async fn find_by_id(&self, id: &SandboxId) -> AppResult<Option<SandboxRow>> {
        let row = sqlx::query_as::<_, SandboxRow>(
            "SELECT id, tenant_id, state, language, vm_pid, vsock_cid, created_at, updated_at, last_job_at, resource_limits FROM sandboxes WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// List sandboxes for a tenant.
    pub async fn list_for_tenant(&self, tenant_id: &TenantId) -> AppResult<Vec<SandboxRow>> {
        let rows = sqlx::query_as::<_, SandboxRow>(
            "SELECT id, tenant_id, state, language, vm_pid, vsock_cid, created_at, updated_at, last_job_at, resource_limits FROM sandboxes WHERE tenant_id = ? ORDER BY created_at DESC",
        )
        .bind(tenant_id.to_string())
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// List available sandboxes for a tenant with specific language.
    pub async fn list_available(
        &self,
        tenant_id: &TenantId,
        language: &Language,
    ) -> AppResult<Vec<SandboxRow>> {
        let rows = sqlx::query_as::<_, SandboxRow>(
            "SELECT id, tenant_id, state, language, vm_pid, vsock_cid, created_at, updated_at, last_job_at, resource_limits FROM sandboxes WHERE tenant_id = ? AND language = ? AND state = ? ORDER BY last_job_at ASC NULLS FIRST",
        )
        .bind(tenant_id.to_string())
        .bind(language.as_str())
        .bind(SandboxState::Ready.as_str())
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Count sandboxes for a tenant.
    pub async fn count_for_tenant(&self, tenant_id: &TenantId) -> AppResult<i64> {
        let result: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM sandboxes WHERE tenant_id = ? AND state NOT IN (?, ?)",
        )
        .bind(tenant_id.to_string())
        .bind(SandboxState::Stopped.as_str())
        .bind(SandboxState::Failed.as_str())
        .fetch_one(self.pool)
        .await?;

        Ok(result.0)
    }

    /// Update sandbox.
    pub async fn update(&self, id: &SandboxId, update: UpdateSandbox) -> AppResult<()> {
        let now = Utc::now();

        // Build dynamic update query
        let mut query = String::from("UPDATE sandboxes SET updated_at = ?");
        let mut bindings: Vec<String> = vec![now.to_rfc3339()];

        if let Some(state) = update.state {
            query.push_str(", state = ?");
            bindings.push(state.as_str().to_string());
        }

        if let Some(vm_pid) = update.vm_pid {
            query.push_str(", vm_pid = ?");
            bindings.push(vm_pid.map(|p| p.to_string()).unwrap_or_else(|| "NULL".to_string()));
        }

        if let Some(vsock_cid) = update.vsock_cid {
            query.push_str(", vsock_cid = ?");
            bindings.push(vsock_cid.map(|c| c.to_string()).unwrap_or_else(|| "NULL".to_string()));
        }

        if let Some(last_job_at) = update.last_job_at {
            query.push_str(", last_job_at = ?");
            bindings.push(last_job_at.to_rfc3339());
        }

        query.push_str(" WHERE id = ?");

        // Execute with proper binding
        let mut q = sqlx::query(&query);
        for binding in &bindings {
            if binding == "NULL" {
                q = q.bind(None::<String>);
            } else {
                q = q.bind(binding);
            }
        }
        q = q.bind(id.to_string());

        q.execute(self.pool).await?;

        debug!("Updated sandbox {}", id);
        Ok(())
    }

    /// Update sandbox state.
    pub async fn update_state(&self, id: &SandboxId, state: SandboxState) -> AppResult<()> {
        self.update(id, UpdateSandbox::state(state)).await
    }

    /// Delete sandbox.
    pub async fn delete(&self, id: &SandboxId) -> AppResult<()> {
        sqlx::query("DELETE FROM sandboxes WHERE id = ?")
            .bind(id.to_string())
            .execute(self.pool)
            .await?;

        debug!("Deleted sandbox {}", id);
        Ok(())
    }

    /// List idle sandboxes older than given seconds.
    pub async fn list_idle_sandboxes(&self, idle_seconds: i64) -> AppResult<Vec<SandboxRow>> {
        let cutoff = Utc::now() - chrono::Duration::seconds(idle_seconds);

        let rows = sqlx::query_as::<_, SandboxRow>(
            r#"
            SELECT id, tenant_id, state, language, vm_pid, vsock_cid, created_at, updated_at, last_job_at, resource_limits
            FROM sandboxes
            WHERE state = ?
            AND (last_job_at IS NULL OR last_job_at < ?)
            AND updated_at < ?
            "#,
        )
        .bind(SandboxState::Ready.as_str())
        .bind(cutoff)
        .bind(cutoff)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }
}

/// Repository for job operations.
pub struct JobRepo<'a> {
    pool: &'a DbPool,
}

impl<'a> JobRepo<'a> {
    pub fn new(pool: &'a DbPool) -> Self {
        Self { pool }
    }

    /// Create a new job.
    pub async fn create(&self, job: CreateJob) -> AppResult<JobRow> {
        let now = Utc::now();
        let deps_json = serde_json::to_string(&job.deps)?;
        let limits_json = serde_json::to_string(&job.resource_limits)?;

        sqlx::query(
            r#"
            INSERT INTO jobs (id, sandbox_id, tenant_id, status, language, code, deps, resource_limits, created_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(job.job_id.to_string())
        .bind(job.sandbox_id.to_string())
        .bind(job.tenant_id.to_string())
        .bind(JobStatus::Queued.as_str())
        .bind(job.language.as_str())
        .bind(&job.code)
        .bind(&deps_json)
        .bind(&limits_json)
        .bind(now)
        .execute(self.pool)
        .await?;

        self.find_by_id(&job.job_id).await?.ok_or_else(|| {
            AppError::internal("Failed to retrieve created job")
        })
    }

    /// Find job by ID.
    pub async fn find_by_id(&self, id: &JobId) -> AppResult<Option<JobRow>> {
        let row = sqlx::query_as::<_, JobRow>(
            "SELECT id, sandbox_id, tenant_id, status, language, code, deps, resource_limits, created_at, started_at, finished_at, exit_code, stdout, stderr, duration_ms FROM jobs WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// List jobs for a tenant.
    pub async fn list_for_tenant(&self, tenant_id: &TenantId, limit: u32) -> AppResult<Vec<JobRow>> {
        let rows = sqlx::query_as::<_, JobRow>(
            "SELECT id, sandbox_id, tenant_id, status, language, code, deps, resource_limits, created_at, started_at, finished_at, exit_code, stdout, stderr, duration_ms FROM jobs WHERE tenant_id = ? ORDER BY created_at DESC LIMIT ?",
        )
        .bind(tenant_id.to_string())
        .bind(limit as i32)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// List jobs for a sandbox.
    pub async fn list_for_sandbox(&self, sandbox_id: &SandboxId) -> AppResult<Vec<JobRow>> {
        let rows = sqlx::query_as::<_, JobRow>(
            "SELECT id, sandbox_id, tenant_id, status, language, code, deps, resource_limits, created_at, started_at, finished_at, exit_code, stdout, stderr, duration_ms FROM jobs WHERE sandbox_id = ? ORDER BY created_at DESC",
        )
        .bind(sandbox_id.to_string())
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Count running jobs for a tenant.
    pub async fn count_running_for_tenant(&self, tenant_id: &TenantId) -> AppResult<i64> {
        let result: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM jobs WHERE tenant_id = ? AND status IN (?, ?)",
        )
        .bind(tenant_id.to_string())
        .bind(JobStatus::Queued.as_str())
        .bind(JobStatus::Running.as_str())
        .fetch_one(self.pool)
        .await?;

        Ok(result.0)
    }

    /// Update job.
    pub async fn update(&self, id: &JobId, update: UpdateJob) -> AppResult<()> {
        let mut query = String::from("UPDATE jobs SET id = id");
        let mut has_updates = false;

        if update.status.is_some() {
            query.push_str(", status = ?");
            has_updates = true;
        }
        if update.started_at.is_some() {
            query.push_str(", started_at = ?");
            has_updates = true;
        }
        if update.finished_at.is_some() {
            query.push_str(", finished_at = ?");
            has_updates = true;
        }
        if update.exit_code.is_some() {
            query.push_str(", exit_code = ?");
            has_updates = true;
        }
        if update.stdout.is_some() {
            query.push_str(", stdout = ?");
            has_updates = true;
        }
        if update.stderr.is_some() {
            query.push_str(", stderr = ?");
            has_updates = true;
        }
        if update.duration_ms.is_some() {
            query.push_str(", duration_ms = ?");
            has_updates = true;
        }

        if !has_updates {
            return Ok(());
        }

        query.push_str(" WHERE id = ?");

        let mut q = sqlx::query(&query);

        if let Some(status) = &update.status {
            q = q.bind(status.as_str());
        }
        if let Some(started_at) = &update.started_at {
            q = q.bind(started_at);
        }
        if let Some(finished_at) = &update.finished_at {
            q = q.bind(finished_at);
        }
        if let Some(exit_code) = &update.exit_code {
            q = q.bind(exit_code);
        }
        if let Some(stdout) = &update.stdout {
            q = q.bind(stdout);
        }
        if let Some(stderr) = &update.stderr {
            q = q.bind(stderr);
        }
        if let Some(duration_ms) = &update.duration_ms {
            q = q.bind(*duration_ms as i64);
        }

        q = q.bind(id.to_string());
        q.execute(self.pool).await?;

        debug!("Updated job {}", id);
        Ok(())
    }

    /// Mark job as started.
    pub async fn mark_started(&self, id: &JobId) -> AppResult<()> {
        self.update(id, UpdateJob::started()).await
    }

    /// Mark job as completed with result.
    pub async fn mark_completed(&self, id: &JobId, result: &sandbox_types::ExecutionResult) -> AppResult<()> {
        self.update(id, UpdateJob::completed(result)).await
    }

    /// Mark job as failed.
    pub async fn mark_failed(&self, id: &JobId, error: &str) -> AppResult<()> {
        self.update(id, UpdateJob::failed(error)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sandbox_types::ResourceLimits;

    async fn setup_test_db() -> DbPool {
        let config = DatabaseConfig {
            url: "sqlite::memory:".to_string(),
            max_connections: 1,
            min_connections: 1,
            connect_timeout_secs: 5,
            run_migrations: true,
        };

        let pool = init_pool(&config).await.unwrap();
        run_migrations(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn test_tenant_crud() {
        let pool = setup_test_db().await;
        let repo = TenantRepo::new(&pool);

        // Create tenant
        let tenant = repo
            .create(CreateTenant {
                name: "Test Tenant".to_string(),
                api_key_hash: "test_hash_123".to_string(),
                max_sandboxes: 10,
                max_concurrency: 5,
                rate_limit: 100,
            })
            .await
            .unwrap();

        assert_eq!(tenant.name, "Test Tenant");

        // Find by ID
        let found = repo.find_by_id(&tenant.tenant_id()).await.unwrap();
        assert!(found.is_some());

        // Find by API key hash
        let found = repo.find_by_api_key_hash("test_hash_123").await.unwrap();
        assert!(found.is_some());

        // List all
        let all = repo.list().await.unwrap();
        assert_eq!(all.len(), 1);
    }

    #[tokio::test]
    async fn test_sandbox_crud() {
        let pool = setup_test_db().await;
        let tenant_repo = TenantRepo::new(&pool);
        let sandbox_repo = SandboxRepo::new(&pool);

        // Create tenant first
        let tenant = tenant_repo
            .create(CreateTenant {
                name: "Test".to_string(),
                api_key_hash: "hash".to_string(),
                max_sandboxes: 10,
                max_concurrency: 5,
                rate_limit: 100,
            })
            .await
            .unwrap();

        // Create sandbox
        let sandbox = sandbox_repo
            .create(CreateSandbox {
                sandbox_id: SandboxId::new(),
                tenant_id: tenant.tenant_id(),
                language: Language::Python,
                resource_limits: ResourceLimits::default(),
            })
            .await
            .unwrap();

        assert_eq!(sandbox.state, "creating");

        // Update state
        sandbox_repo
            .update_state(&sandbox.sandbox_id(), SandboxState::Ready)
            .await
            .unwrap();

        let updated = sandbox_repo.find_by_id(&sandbox.sandbox_id()).await.unwrap().unwrap();
        assert_eq!(updated.state, "ready");

        // Count
        let count = sandbox_repo.count_for_tenant(&tenant.tenant_id()).await.unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn test_job_crud() {
        let pool = setup_test_db().await;
        let tenant_repo = TenantRepo::new(&pool);
        let sandbox_repo = SandboxRepo::new(&pool);
        let job_repo = JobRepo::new(&pool);

        // Create tenant and sandbox
        let tenant = tenant_repo
            .create(CreateTenant {
                name: "Test".to_string(),
                api_key_hash: "hash".to_string(),
                max_sandboxes: 10,
                max_concurrency: 5,
                rate_limit: 100,
            })
            .await
            .unwrap();

        let sandbox = sandbox_repo
            .create(CreateSandbox {
                sandbox_id: SandboxId::new(),
                tenant_id: tenant.tenant_id(),
                language: Language::Python,
                resource_limits: ResourceLimits::default(),
            })
            .await
            .unwrap();

        // Create job
        let job = job_repo
            .create(CreateJob {
                job_id: JobId::new(),
                sandbox_id: sandbox.sandbox_id(),
                tenant_id: tenant.tenant_id(),
                language: Language::Python,
                code: "print('hello')".to_string(),
                deps: vec![],
                resource_limits: ResourceLimits::default(),
            })
            .await
            .unwrap();

        assert_eq!(job.status, "queued");

        // Mark started
        job_repo.mark_started(&job.job_id()).await.unwrap();
        let updated = job_repo.find_by_id(&job.job_id()).await.unwrap().unwrap();
        assert_eq!(updated.status, "running");

        // Mark completed
        let result = sandbox_types::ExecutionResult::new(
            job.job_id(),
            0,
            "hello\n".to_string(),
            String::new(),
            100,
        );
        job_repo.mark_completed(&job.job_id(), &result).await.unwrap();

        let final_job = job_repo.find_by_id(&job.job_id()).await.unwrap().unwrap();
        assert_eq!(final_job.status, "completed");
        assert_eq!(final_job.exit_code, Some(0));
    }
}
