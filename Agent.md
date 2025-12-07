# Sandbox Orchestrator - Complete Codebase Documentation

## Table of Contents

1. [Project Overview](#project-overview)
2. [Architecture](#architecture)
3. [Directory Structure](#directory-structure)
4. [Core Components](#core-components)
5. [Technology Stack](#technology-stack)
6. [API Reference](#api-reference)
7. [Data Models](#data-models)
8. [Configuration](#configuration)
9. [Code Flow](#code-flow)
10. [Guest Agent](#guest-agent)
11. [Security](#security)
12. [Deployment](#deployment)

---

## Project Overview

**Sandbox Orchestrator** is a production-ready sandbox orchestration service that uses Firecracker micro-VMs to execute untrusted code safely and at scale. Similar to e2b.dev, this system provides isolated execution environments for running arbitrary code with resource limits and multi-tenant support.

### Key Features

- **Firecracker-based VM Isolation**: Each sandbox runs in its own micro-VM for complete isolation
- **Multi-Tenant Architecture**: API key authentication with per-tenant resource limits
- **Multiple Language Support**: Python, JavaScript/Node.js, and more
- **Asynchronous Job Processing**: Queue-based architecture for efficient job handling
- **Real-Time Log Streaming**: WebSocket support for live output streaming
- **Resource Management**: Configurable CPU, memory, and timeout limits
- **Sandbox Reuse**: Efficient warm sandbox pools for reduced latency

### Use Cases

- Code execution platforms
- Online IDEs and playgrounds
- Automated testing environments
- Educational coding platforms
- API testing and development
- Secure code evaluation services

---

## Architecture

### High-Level Architecture Diagram

```
┌─────────────────────────────────────────────────────────────────────────────┐
│                        CLIENT LAYER                                          │
│  ┌─────────────┐  ┌─────────────┐  ┌─────────────┐  ┌─────────────┐        │
│  │  REST API   │  │  WebSocket  │  │  Python SDK │  │  CLI Tools  │        │
│  └──────┬──────┘  └──────┬──────┘  └──────┬──────┘  └──────┬──────┘        │
└─────────┼────────────────┼────────────────┼────────────────┼────────────────┘
          │                │                │                │
          └────────────────┴────────────────┴────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                        API GATEWAY LAYER                                     │
│  ┌─────────────────────────────────────────────────────────────────────┐   │
│  │                     HTTP Server (Axum)                               │   │
│  │  • /v1/sandboxes (CRUD)        • /v1/execute (sync)                 │   │
│  │  • /v1/jobs (async)            • /v1/jobs/{id}/logs/ws              │   │
│  │  • /health                     • /v1/stats                          │   │
│  └─────────────────────────────────────────────────────────────────────┘   │
│  ┌─────────────────────────────────────────────────────────────────────┐   │
│  │                  Authentication Middleware                           │   │
│  │  • X-API-Key header validation  • SHA256 key hashing                │   │
│  │  • Tenant context injection     • Rate limiting                      │   │
│  └─────────────────────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                        ORCHESTRATION LAYER                                   │
│  ┌─────────────────┐  ┌─────────────────┐  ┌─────────────────────────────┐ │
│  │    Scheduler    │  │   Job Runner    │  │       VM Manager            │ │
│  │                 │  │                 │  │                             │ │
│  │ • Job queuing   │  │ • Worker pool   │  │ • Sandbox lifecycle         │ │
│  │ • Allocation    │  │ • Execution     │  │ • Instance tracking         │ │
│  │ • Limits        │  │ • Retry logic   │  │ • Health monitoring         │ │
│  └─────────────────┘  └─────────────────┘  └─────────────────────────────┘ │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                        VM BACKEND LAYER                                      │
│  ┌─────────────────────────────────────────────────────────────────────┐   │
│  │                    Firecracker Backend                               │   │
│  │  • VM process spawning          • VSOCK communication               │   │
│  │  • Firecracker API client       • CID allocation                    │   │
│  │  • Jailer integration           • Health checks                     │   │
│  └─────────────────────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                              VSOCK Protocol
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                        GUEST VM LAYER                                        │
│  ┌─────────────────────────────────────────────────────────────────────┐   │
│  │                    Firecracker Micro-VM                              │   │
│  │  ┌───────────────────────────────────────────────────────────────┐  │   │
│  │  │                   Guest Agent (Python)                         │  │   │
│  │  │  • VSOCK listener (port 5000)  • Dependency installation      │  │   │
│  │  │  • Code execution              • Output capture                │  │   │
│  │  │  • Timeout enforcement         • Signal handling               │  │   │
│  │  └───────────────────────────────────────────────────────────────┘  │   │
│  └─────────────────────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                        PERSISTENCE LAYER                                     │
│  ┌────────────────────────────┐  ┌────────────────────────────────────────┐│
│  │   SQLite (Development)     │  │   PostgreSQL (Production)              ││
│  │                            │  │                                        ││
│  │  Tables:                   │  │  Tables:                               ││
│  │  • tenants                 │  │  • tenants                             ││
│  │  • sandboxes               │  │  • sandboxes                           ││
│  │  • jobs                    │  │  • jobs                                ││
│  └────────────────────────────┘  └────────────────────────────────────────┘│
└─────────────────────────────────────────────────────────────────────────────┘
```

### Design Patterns

| Pattern | Location | Purpose |
|---------|----------|---------|
| **Repository Pattern** | `db.rs` | Centralized database access via `TenantRepo`, `SandboxRepo`, `JobRepo` |
| **Builder Pattern** | `vm_config.rs` | Flexible VM configuration with `VmConfigBuilder` |
| **Trait-Based Abstraction** | `lib.rs` (backend) | `VmBackend` trait for pluggable backends |
| **Middleware Pattern** | `auth.rs` | API key validation and tenant extraction |
| **Channel-Based Concurrency** | `scheduler.rs` | mpsc for job queue, broadcast for completions |
| **State Machine** | `models.rs` | Sandbox states and job status transitions |

---

## Directory Structure

```
sandbox-orchestrator/
├── crates/                          # Rust workspace crates
│   ├── orchestrator/                # Main HTTP/WebSocket server
│   │   └── src/
│   │       ├── main.rs              # Application entry point
│   │       ├── config.rs            # Configuration loading
│   │       ├── auth.rs              # Authentication middleware
│   │       ├── db.rs                # Database operations
│   │       ├── models.rs            # ORM models
│   │       ├── http_api.rs          # HTTP request handlers
│   │       ├── ws_api.rs            # WebSocket handlers
│   │       ├── scheduler.rs         # Job queue management
│   │       ├── vm_manager.rs        # VM lifecycle management
│   │       ├── job_runner.rs        # Background job execution
│   │       ├── error.rs             # Error types
│   │       └── telemetry.rs         # Logging/tracing setup
│   │
│   ├── sandbox-types/               # Shared type definitions
│   │   └── src/
│   │       └── lib.rs               # All shared types and enums
│   │
│   └── vm-backend-firecracker/      # Firecracker VM backend
│       └── src/
│           ├── lib.rs               # VmBackend trait + MockVmBackend
│           ├── firecracker_backend.rs # Firecracker implementation
│           ├── firecracker_client.rs  # Firecracker API client
│           ├── vm_config.rs         # VM configuration builder
│           ├── vm_instance.rs       # Running VM instance
│           ├── vsock.rs             # VSOCK protocol
│           └── error.rs             # Backend error types
│
├── agent/                           # Guest agent (runs inside VMs)
│   └── sandbox-agent.py             # Main Python agent
│
├── guest-agent/                     # Alternative guest agent implementations
│   ├── agent.py                     # VSOCK-based agent variant
│   ├── agent_py2.py                 # Python 2 compatible variant
│   ├── agent-init.sh                # VM init script
│   ├── guest-agent.service          # systemd service definition
│   └── init-wrapper.sh              # Init wrapper script
│
├── examples/                        # Client examples
│   └── simple_client.py             # Python API client example
│
├── migrations/                      # Database migrations
│   └── 001_initial.sql              # Initial schema
│
├── scripts/                         # Helper scripts
│   └── firecracker-config.json      # Example Firecracker config
│
├── Cargo.toml                       # Workspace configuration
├── Cargo.lock                       # Dependency lock file
├── sandbox-orchestrator.toml        # Application configuration
└── README.md                        # Project documentation
```

---

## Core Components

### 1. Orchestrator (`crates/orchestrator/`)

The main application crate containing the HTTP server and orchestration logic.

#### Key Files

| File | Purpose |
|------|---------|
| `main.rs` | Entry point; server initialization, routing, background tasks |
| `config.rs` | Configuration loading from TOML and environment variables |
| `auth.rs` | API key validation, tenant context middleware |
| `db.rs` | Database connection pooling, repository implementations |
| `models.rs` | ORM models: `TenantRow`, `SandboxRow`, `JobRow` |
| `http_api.rs` | HTTP handlers for all REST endpoints |
| `ws_api.rs` | WebSocket handler for log streaming |
| `scheduler.rs` | Job queue, sandbox allocation, concurrency control |
| `vm_manager.rs` | Sandbox lifecycle, backend integration |
| `job_runner.rs` | Background worker pool for job execution |
| `error.rs` | Custom error types with HTTP status mapping |
| `telemetry.rs` | Structured logging and tracing configuration |

#### Initialization Sequence

```rust
// Pseudocode of main.rs initialization
1. Parse CLI arguments (--config, --port, --log-level)
2. Load configuration (TOML file + environment overrides)
3. Validate configuration
4. Initialize telemetry (logging/tracing)
5. Initialize database pool and run migrations
6. Create test tenant if --create-test-tenant
7. Initialize VM manager with Firecracker backend
8. Initialize scheduler and job runner
9. Start background tasks:
   - Job runner workers (configurable count)
   - Idle sandbox cleanup (every 60s)
   - Health check (every 30s)
10. Build Axum router with routes and middleware
11. Start HTTP server with graceful shutdown
12. Cleanup on shutdown (stop all VMs)
```

### 2. Sandbox Types (`crates/sandbox-types/`)

Shared type definitions used across all crates.

#### Type Categories

**ID Types (strongly-typed identifiers)**
```rust
pub struct SandboxId(Uuid);
pub struct JobId(Uuid);
pub struct TenantId(Uuid);
pub struct ApiKeyId(String);
```

**Enums**
```rust
pub enum Language {
    Python,
    JavaScript,
    TypeScript,
    // ...
}

pub enum SandboxState {
    Creating,
    Ready,
    Busy,
    Stopped,
    Failed,
}

pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}
```

**Request/Response Types**
```rust
pub struct ExecutionRequest {
    pub language: Language,
    pub code: String,
    pub deps: Option<Vec<String>>,
    pub timeout_ms: Option<u64>,
}

pub struct ExecutionResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}
```

### 3. VM Backend (`crates/vm-backend-firecracker/`)

Firecracker-specific VM management implementation.

#### VmBackend Trait

```rust
#[async_trait]
pub trait VmBackend: Send + Sync {
    async fn create_vm(&self, config: VmConfig) -> Result<VmInstance>;
    async fn start_vm(&self, instance: &VmInstance) -> Result<()>;
    async fn stop_vm(&self, instance: &VmInstance) -> Result<()>;
    async fn execute_job(&self, instance: &VmInstance, job: VmJobRequest) -> Result<VmJobResult>;
    async fn health_check(&self, instance: &VmInstance) -> Result<bool>;
}
```

#### VSOCK Protocol

Binary frame format for host-guest communication:

```
┌─────────────┬─────────────────┬─────────────────────────────────┐
│ Type (1B)   │ Length (4B LE)  │ Payload (N bytes)               │
└─────────────┴─────────────────┴─────────────────────────────────┘

Message Types:
- 0x01: JobRequest (host → guest)
- 0x02: JobResult (guest → host)
- 0x03: Ping (host → guest)
- 0x04: Pong (guest → host)
- 0x05: LogMessage (guest → host)
- 0xFF: Error (bidirectional)
```

### 4. Guest Agent (`agent/sandbox-agent.py`)

Python script running inside Firecracker VMs.

**Responsibilities:**
- Listen on VSOCK port 5000
- Parse job requests
- Install dependencies (pip, npm)
- Execute code in subprocess
- Capture stdout/stderr
- Enforce timeouts
- Return results via VSOCK

**Execution Flow:**
```python
1. Initialize VSOCK listener on port 5000
2. Accept connection from host
3. Read frame header (type + length)
4. Parse JSON payload
5. Install dependencies if specified
6. Execute code with timeout
7. Capture output streams
8. Encode result as VSOCK frame
9. Send result to host
10. Return to step 2
```

---

## Technology Stack

### Core Technologies

| Category | Technology | Version | Purpose |
|----------|------------|---------|---------|
| **Language** | Rust | 2021 edition | System programming, safety |
| **Runtime** | Tokio | 1.35 | Async runtime with full features |
| **Web Framework** | Axum | 0.7 | HTTP/WebSocket routing |
| **HTTP** | Hyper | 1.1 | HTTP client/server |
| **Database** | SQLx | 0.7 | Async SQL with compile-time checks |
| **Config** | Figment | 0.10 | TOML + env var configuration |
| **Serialization** | Serde | 1.0 | JSON serialization |
| **Logging** | Tracing | 0.1 | Structured logging |

### Rust Dependencies

```toml
[workspace.dependencies]
# Async Runtime
tokio = { version = "1.35", features = ["full"] }
tokio-util = "0.7"
tokio-stream = "0.1"

# Web Framework
axum = { version = "0.7", features = ["ws"] }
tower = "0.4"
tower-http = { version = "0.5", features = ["cors", "trace"] }
hyper = { version = "1.1", features = ["full"] }

# Database
sqlx = { version = "0.7", features = ["runtime-tokio", "sqlite", "postgres"] }

# Serialization
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"

# Configuration
figment = { version = "0.10", features = ["toml", "env"] }

# CLI
clap = { version = "4.4", features = ["derive"] }

# Logging
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["json", "env-filter"] }

# Error Handling
thiserror = "1.0"
anyhow = "1.0"

# Utilities
uuid = { version = "1.6", features = ["v4", "serde"] }
chrono = { version = "0.4", features = ["serde"] }
async-trait = "0.1"
futures = "0.3"
bytes = "1.5"
parking_lot = "0.12"
dashmap = "5.5"

# Security
sha2 = "0.10"
hex = "0.4"
base64 = "0.21"

# Unix/Linux
nix = { version = "0.27", features = ["signal", "process"] }
libc = "0.2"
tokio-vsock = "0.5"  # Linux only
```

### Guest Agent Requirements

- Python 3.8+
- Standard library only (no external dependencies)
- Modules: `socket`, `subprocess`, `json`, `tempfile`, `threading`, `signal`

---

## API Reference

### Authentication

All endpoints except `/health` require API key authentication:

```
Header: X-API-Key: sk_your_api_key_here
```

Keys are hashed with SHA256 and compared against tenant records.

### Endpoints

#### Health Check

```http
GET /health

Response: 200 OK
{
  "status": "healthy",
  "version": "0.1.0"
}
```

#### Sandbox Management

**Create Sandbox**
```http
POST /v1/sandboxes
Content-Type: application/json
X-API-Key: sk_xxx

{
  "language": "python",
  "memory_mb": 256,
  "cpu": 1.0,
  "timeout_ms": 60000
}

Response: 201 Created
{
  "id": "550e8400-e29b-41d4-a716-446655440000",
  "tenant_id": "...",
  "language": "python",
  "state": "creating",
  "created_at": "2024-01-15T10:30:00Z"
}
```

**List Sandboxes**
```http
GET /v1/sandboxes
X-API-Key: sk_xxx

Response: 200 OK
{
  "sandboxes": [
    {
      "id": "...",
      "language": "python",
      "state": "ready",
      ...
    }
  ],
  "total": 5
}
```

**Get Sandbox**
```http
GET /v1/sandboxes/{id}
X-API-Key: sk_xxx

Response: 200 OK
{
  "id": "...",
  "language": "python",
  "state": "ready",
  ...
}
```

**Delete Sandbox**
```http
DELETE /v1/sandboxes/{id}
X-API-Key: sk_xxx

Response: 204 No Content
```

#### Job Management

**Submit Job (Async)**
```http
POST /v1/jobs
Content-Type: application/json
X-API-Key: sk_xxx

{
  "language": "python",
  "code": "print('Hello, World!')",
  "deps": ["requests", "numpy"],
  "timeout_ms": 30000,
  "sandbox_id": null  // Optional: use specific sandbox
}

Response: 202 Accepted
{
  "job_id": "550e8400-e29b-41d4-a716-446655440001",
  "status": "queued"
}
```

**Execute Code (Sync)**
```http
POST /v1/execute
Content-Type: application/json
X-API-Key: sk_xxx

{
  "language": "javascript",
  "code": "console.log(1 + 1)",
  "timeout_ms": 5000
}

Response: 200 OK
{
  "exit_code": 0,
  "stdout": "2\n",
  "stderr": "",
  "duration_ms": 45
}
```

**Get Job Status/Result**
```http
GET /v1/jobs/{id}
X-API-Key: sk_xxx

Response: 200 OK
{
  "id": "...",
  "status": "completed",
  "exit_code": 0,
  "stdout": "Hello, World!\n",
  "stderr": "",
  "duration_ms": 123,
  "created_at": "...",
  "finished_at": "..."
}
```

**List Jobs**
```http
GET /v1/jobs?status=completed&limit=20
X-API-Key: sk_xxx

Response: 200 OK
{
  "jobs": [...],
  "total": 100,
  "page": 1
}
```

**Cancel Job**
```http
POST /v1/jobs/{id}/cancel
X-API-Key: sk_xxx

Response: 200 OK
{
  "id": "...",
  "status": "cancelled"
}
```

#### WebSocket Log Streaming

```javascript
// Connect to WebSocket
const ws = new WebSocket('ws://localhost:8080/v1/jobs/{id}/logs/ws');

// Send authentication
ws.onopen = () => {
  ws.send(JSON.stringify({ api_key: 'sk_xxx' }));
};

// Receive logs
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data);
  // msg.type: 'stdout' | 'stderr' | 'status' | 'complete'
  // msg.data: string content
  console.log(msg);
};
```

#### Statistics

```http
GET /v1/stats
X-API-Key: sk_xxx

Response: 200 OK
{
  "sandboxes": {
    "total": 10,
    "ready": 8,
    "busy": 2
  },
  "jobs": {
    "queued": 5,
    "running": 2,
    "completed_today": 150
  }
}
```

---

## Data Models

### Database Schema

```sql
-- Tenants (customers/organizations)
CREATE TABLE tenants (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    api_key_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    max_sandboxes INTEGER NOT NULL DEFAULT 10,
    max_concurrency INTEGER NOT NULL DEFAULT 5,
    rate_limit INTEGER NOT NULL DEFAULT 100
);

-- Sandboxes (VM instances)
CREATE TABLE sandboxes (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    state TEXT NOT NULL DEFAULT 'creating',
    language TEXT NOT NULL,
    vm_pid INTEGER,
    vsock_cid INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_job_at TEXT,
    resource_limits TEXT  -- JSON
);

-- Jobs (execution requests)
CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    sandbox_id TEXT REFERENCES sandboxes(id),
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    status TEXT NOT NULL DEFAULT 'queued',
    language TEXT NOT NULL,
    code TEXT NOT NULL,
    deps TEXT,  -- JSON array
    resource_limits TEXT,  -- JSON
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    started_at TEXT,
    finished_at TEXT,
    exit_code INTEGER,
    stdout TEXT,
    stderr TEXT,
    duration_ms INTEGER
);

-- Indexes
CREATE INDEX idx_sandboxes_tenant ON sandboxes(tenant_id);
CREATE INDEX idx_sandboxes_state ON sandboxes(state);
CREATE INDEX idx_jobs_tenant ON jobs(tenant_id);
CREATE INDEX idx_jobs_status ON jobs(status);
CREATE INDEX idx_jobs_sandbox ON jobs(sandbox_id);
```

### State Transitions

**Sandbox States**
```
                    ┌──────────────┐
                    │   Creating   │
                    └──────┬───────┘
                           │ (VM ready)
                           ▼
    ┌───────────────►  Ready  ◄───────────────┐
    │                    │                     │
    │              (job assigned)              │
    │                    ▼                     │
    │                  Busy  ──────────────────┘
    │                    │         (job complete)
    │              (error/timeout)
    │                    ▼
    │                 Failed
    │
    └── (cleanup) ── Stopped
```

**Job States**
```
    ┌──────────────┐
    │    Queued    │
    └──────┬───────┘
           │ (worker picks up)
           ▼
    ┌──────────────┐
    │   Running    │
    └──────┬───────┘
           │
     ┌─────┼─────┐
     │     │     │
     ▼     ▼     ▼
Completed Failed Cancelled
```

---

## Configuration

### Configuration File (`sandbox-orchestrator.toml`)

```toml
# HTTP Server Configuration
[http]
bind = "0.0.0.0"
port = 8080
request_timeout_secs = 300
cors_enabled = true
cors_origins = []  # Empty = allow all

# Database Configuration
[db]
url = "sqlite://sandbox.db?mode=rwc"  # Or PostgreSQL
max_connections = 10
min_connections = 1
connect_timeout_secs = 30
run_migrations = true

# Firecracker Paths
[paths]
firecracker_binary = "/usr/local/bin/firecracker"
kernel_image = "/var/lib/firecracker/vmlinux"
rootfs_image = "/var/lib/firecracker/rootfs.ext4"
vm_state_base_dir = "/var/lib/sandbox-orchestrator/vms"
jailer_binary = "/usr/local/bin/jailer"  # Optional

# Resource Limits
[limits]
default_memory_mb = 128
max_memory_mb = 2048
default_cpu = 1.0
max_cpu = 4.0
default_timeout_ms = 30000
max_timeout_ms = 300000
sandbox_idle_timeout_secs = 300

# Per-Tenant Defaults
[tenant]
max_sandboxes = 10
max_concurrency = 5
default_rate_limit = 100

# Logging
[logging]
level = "info"  # trace, debug, info, warn, error
format = "pretty"  # pretty or json
timestamps = true
file_line = false
```

### Environment Variable Overrides

Format: `SANDBOX_<SECTION>__<KEY>`

```bash
# Examples
export SANDBOX_HTTP__PORT=9000
export SANDBOX_DB__URL="postgres://user:pass@localhost/sandbox"
export SANDBOX_LOGGING__LEVEL=debug
export SANDBOX_LIMITS__MAX_MEMORY_MB=4096
```

### CLI Arguments

```bash
sandbox-orchestrator [OPTIONS]

Options:
  -c, --config <FILE>          Configuration file path [default: sandbox-orchestrator.toml]
  -p, --port <PORT>            Override HTTP port
  -l, --log-level <LEVEL>      Override log level [trace|debug|info|warn|error]
      --create-test-tenant     Create a test tenant on startup
  -h, --help                   Print help
  -V, --version                Print version
```

---

## Code Flow

### Job Execution Flow (Detailed)

```
┌─────────────────────────────────────────────────────────────────────────────┐
│ 1. CLIENT REQUEST                                                           │
│    POST /v1/jobs { language: "python", code: "print('hi')" }               │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 2. AUTHENTICATION (auth.rs)                                                 │
│    • Extract X-API-Key header                                               │
│    • Hash key with SHA256                                                   │
│    • Query tenant by api_key_hash                                           │
│    • Inject AuthenticatedTenant into request extensions                     │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 3. REQUEST HANDLING (http_api.rs::submit_job)                               │
│    • Validate request (language, code length, limits)                       │
│    • Check tenant sandbox/concurrency limits                                │
│    • Call scheduler.schedule_job()                                          │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 4. SCHEDULING (scheduler.rs)                                                │
│    • Create job record in database (status: queued)                         │
│    • Find or create sandbox:                                                │
│      - Check for idle ready sandbox with matching language                  │
│      - Or request new sandbox creation                                      │
│    • Enqueue job to mpsc channel                                            │
│    • Return job_id to client (202 Accepted)                                 │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 5. JOB RUNNER (job_runner.rs) - Background Task                             │
│    • Acquire worker permit (semaphore)                                      │
│    • Receive job from queue                                                 │
│    • Update job status: running                                             │
│    • Get VM instance from VM manager                                        │
│    • Build VmJobRequest                                                     │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 6. VM MANAGER (vm_manager.rs)                                               │
│    • Get sandbox metadata from cache/database                               │
│    • Call backend.execute_job(instance, request)                            │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 7. FIRECRACKER BACKEND (firecracker_backend.rs)                             │
│    • Connect to VM via VSOCK (CID:port)                                     │
│    • Encode VmJobRequest as VSOCK frame                                     │
│    • Send frame to guest agent                                              │
│    • Wait for VmJobResult with timeout                                      │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                              VSOCK Frame
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 8. GUEST AGENT (sandbox-agent.py) - Inside VM                               │
│    • Decode frame header (type, length)                                     │
│    • Parse JSON payload                                                     │
│    • If deps specified:                                                     │
│      - pip install (Python) or npm install (JS)                             │
│    • Write code to temp file                                                │
│    • Execute with subprocess:                                               │
│      - Set timeout via signal.alarm()                                       │
│      - Capture stdout/stderr                                                │
│    • Build result JSON                                                      │
│    • Encode as VSOCK frame                                                  │
│    • Send to host                                                           │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                              VSOCK Frame
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 9. RESULT HANDLING                                                          │
│    • Backend receives VmJobResult                                           │
│    • Job runner updates database:                                           │
│      - status: completed/failed                                             │
│      - exit_code, stdout, stderr, duration_ms                               │
│    • Publish to broadcast channel (for WebSocket clients)                   │
│    • Release worker permit                                                  │
│    • Mark sandbox as ready (not busy)                                       │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│ 10. CLIENT RETRIEVAL                                                        │
│     • Poll GET /v1/jobs/{id} until status != running                        │
│     • Or receive completion via WebSocket                                   │
│     • Response includes exit_code, stdout, stderr, duration                 │
└─────────────────────────────────────────────────────────────────────────────┘
```

---

## Guest Agent

### Overview

The guest agent (`agent/sandbox-agent.py`) runs inside each Firecracker VM and handles code execution requests.

### Features

- **VSOCK Communication**: Listens on port 5000 for host connections
- **Multi-Language Support**: Python, JavaScript/Node.js
- **Dependency Management**: Installs pip/npm packages before execution
- **Timeout Enforcement**: Uses SIGALRM for reliable timeout handling
- **Output Capture**: Captures stdout and stderr separately
- **Clean Environment**: Each execution runs in isolated temp directory

### Protocol Messages

```python
# Request (host → guest)
{
    "type": "job_request",
    "job_id": "uuid",
    "language": "python",
    "code": "print('hello')",
    "deps": ["requests"],
    "timeout_ms": 30000
}

# Result (guest → host)
{
    "type": "job_result",
    "job_id": "uuid",
    "exit_code": 0,
    "stdout": "hello\n",
    "stderr": "",
    "duration_ms": 45
}

# Ping/Pong (health check)
{ "type": "ping" }
{ "type": "pong" }

# Error
{
    "type": "error",
    "message": "Timeout exceeded"
}
```

### Execution Process

```python
def execute_job(request):
    # 1. Create temp directory
    work_dir = tempfile.mkdtemp()

    # 2. Install dependencies
    if request.deps:
        if request.language == "python":
            subprocess.run(["pip", "install"] + request.deps)
        elif request.language in ["javascript", "nodejs"]:
            subprocess.run(["npm", "install"] + request.deps)

    # 3. Write code to file
    if request.language == "python":
        code_file = os.path.join(work_dir, "main.py")
        cmd = ["python3", code_file]
    elif request.language in ["javascript", "nodejs"]:
        code_file = os.path.join(work_dir, "main.js")
        cmd = ["node", code_file]

    with open(code_file, "w") as f:
        f.write(request.code)

    # 4. Execute with timeout
    start = time.time()
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            timeout=request.timeout_ms / 1000,
            cwd=work_dir
        )
        return {
            "exit_code": proc.returncode,
            "stdout": proc.stdout.decode(),
            "stderr": proc.stderr.decode(),
            "duration_ms": (time.time() - start) * 1000
        }
    except subprocess.TimeoutExpired:
        return {
            "exit_code": -1,
            "stdout": "",
            "stderr": "Execution timeout",
            "duration_ms": request.timeout_ms
        }
    finally:
        # 5. Cleanup
        shutil.rmtree(work_dir)
```

---

## Security

### Isolation Layers

1. **VM-Level Isolation**: Each sandbox runs in a separate Firecracker micro-VM
2. **Network Isolation**: VMs have no network access by default
3. **Resource Limits**: CPU, memory, and timeout limits enforced
4. **Tenant Isolation**: API keys ensure tenants only access their resources
5. **Jailer Support**: Optional additional sandboxing via Firecracker jailer

### API Key Security

```rust
// Key storage and comparison
let key_hash = hex::encode(Sha256::digest(api_key.as_bytes()));
let tenant = db.get_tenant_by_api_key_hash(&key_hash).await?;
```

- Keys are never stored in plaintext
- SHA256 hashing for all comparisons
- Timing-safe comparison to prevent timing attacks

### Best Practices

1. **Use HTTPS in Production**: Always terminate TLS in front of the service
2. **Rotate API Keys**: Implement key rotation for tenants
3. **Enable Jailer**: Use Firecracker jailer for additional isolation
4. **Limit Resources**: Set appropriate limits for CPU, memory, and timeout
5. **Monitor Usage**: Track job execution for anomalies
6. **Regular Updates**: Keep Firecracker and kernel images updated

---

## Deployment

### Prerequisites

- Linux host (Firecracker is Linux-only)
- KVM support enabled
- Firecracker binary installed
- Linux kernel (vmlinux) for VMs
- Root filesystem (rootfs.ext4) with guest agent

### Quick Start

```bash
# 1. Build the project
cargo build --release

# 2. Create configuration
cp sandbox-orchestrator.example.toml sandbox-orchestrator.toml
# Edit configuration as needed

# 3. Initialize database
./target/release/sandbox-orchestrator --create-test-tenant

# 4. Run the server
./target/release/sandbox-orchestrator
```

### Production Deployment

```bash
# Using systemd
sudo cp sandbox-orchestrator.service /etc/systemd/system/
sudo systemctl enable sandbox-orchestrator
sudo systemctl start sandbox-orchestrator

# Environment-based configuration
export SANDBOX_DB__URL="postgres://user:pass@localhost/sandbox"
export SANDBOX_HTTP__PORT=8080
export SANDBOX_LOGGING__LEVEL=info
export SANDBOX_LOGGING__FORMAT=json
```

### Docker Deployment

```dockerfile
FROM rust:1.75 as builder
WORKDIR /app
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y libssl3 ca-certificates
COPY --from=builder /app/target/release/sandbox-orchestrator /usr/local/bin/
COPY sandbox-orchestrator.toml /etc/sandbox-orchestrator/
CMD ["sandbox-orchestrator", "-c", "/etc/sandbox-orchestrator/sandbox-orchestrator.toml"]
```

### Health Monitoring

```bash
# Health check endpoint
curl http://localhost:8080/health

# Prometheus metrics (if enabled)
curl http://localhost:8080/metrics

# Check VM health
curl -H "X-API-Key: sk_xxx" http://localhost:8080/v1/stats
```

---

## Development

### Building

```bash
# Debug build
cargo build

# Release build
cargo build --release

# Run tests
cargo test

# Run with logging
RUST_LOG=debug cargo run
```

### Testing Without Firecracker

The codebase includes a `MockVmBackend` for testing:

```rust
// In tests
let backend = MockVmBackend::new();
let vm_manager = VmManager::new(Arc::new(backend));
```

### Adding New Language Support

1. Update `Language` enum in `sandbox-types/src/lib.rs`
2. Add execution handler in guest agent
3. Update API documentation
4. Add integration tests

### Code Style

- Follow Rust conventions (rustfmt, clippy)
- Use async/await for all I/O
- Prefer Result over panics
- Document public APIs

---

## Troubleshooting

### Common Issues

**VM Creation Fails**
```
Error: Failed to create VM: Firecracker binary not found
Solution: Set correct path in [paths.firecracker_binary]
```

**VSOCK Connection Timeout**
```
Error: Agent not ready within timeout
Solution: Check guest agent is running, verify VSOCK CID
```

**Database Errors**
```
Error: Database connection failed
Solution: Check DB URL, ensure SQLite file is writable
```

**Permission Denied**
```
Error: Cannot access /dev/kvm
Solution: Add user to kvm group: sudo usermod -aG kvm $USER
```

### Debugging

```bash
# Enable debug logging
RUST_LOG=sandbox_orchestrator=debug cargo run

# Trace all requests
RUST_LOG=tower_http=trace cargo run

# Check VM status
ls -la /var/lib/sandbox-orchestrator/vms/

# Monitor Firecracker logs
journalctl -u sandbox-orchestrator -f
```

---

## Contributing

1. Fork the repository
2. Create a feature branch
3. Make changes with tests
4. Run `cargo fmt` and `cargo clippy`
5. Submit a pull request

---

## License

[Add appropriate license information]

---

## Support

- Documentation: This file
- Issues: GitHub Issues
- Discussions: GitHub Discussions

---

*This documentation is auto-generated and maintained alongside the codebase.*
