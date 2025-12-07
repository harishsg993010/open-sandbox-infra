-- Initial database schema for Sandbox Orchestrator
-- This migration creates the core tables for tenants, sandboxes, and jobs.

-- Tenants table
-- Stores tenant (customer) information and API keys
CREATE TABLE IF NOT EXISTS tenants (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    api_key_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    max_sandboxes INTEGER NOT NULL DEFAULT 10,
    max_concurrency INTEGER NOT NULL DEFAULT 5,
    rate_limit INTEGER NOT NULL DEFAULT 100,
    is_active INTEGER NOT NULL DEFAULT 1
);

-- Index for API key lookup
CREATE INDEX IF NOT EXISTS idx_tenants_api_key ON tenants(api_key_hash);

-- Sandboxes table
-- Stores sandbox (VM) metadata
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
    FOREIGN KEY (tenant_id) REFERENCES tenants(id) ON DELETE CASCADE
);

-- Indexes for sandbox queries
CREATE INDEX IF NOT EXISTS idx_sandboxes_tenant ON sandboxes(tenant_id);
CREATE INDEX IF NOT EXISTS idx_sandboxes_state ON sandboxes(state);
CREATE INDEX IF NOT EXISTS idx_sandboxes_tenant_state ON sandboxes(tenant_id, state);
CREATE INDEX IF NOT EXISTS idx_sandboxes_last_job ON sandboxes(last_job_at);

-- Jobs table
-- Stores job execution records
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
    FOREIGN KEY (sandbox_id) REFERENCES sandboxes(id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id) REFERENCES tenants(id) ON DELETE CASCADE
);

-- Indexes for job queries
CREATE INDEX IF NOT EXISTS idx_jobs_tenant ON jobs(tenant_id);
CREATE INDEX IF NOT EXISTS idx_jobs_sandbox ON jobs(sandbox_id);
CREATE INDEX IF NOT EXISTS idx_jobs_status ON jobs(status);
CREATE INDEX IF NOT EXISTS idx_jobs_created ON jobs(created_at);
CREATE INDEX IF NOT EXISTS idx_jobs_tenant_status ON jobs(tenant_id, status);
