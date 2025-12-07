# Sandbox Orchestrator

A production-ready sandbox orchestration service written in Rust that uses **Firecracker micro-VMs** to execute untrusted code safely and at scale. Similar to [e2b](https://e2b.dev), this system provides isolated execution environments for running arbitrary code with resource limits and multi-tenant support.

## Architecture

```
┌─────────────────────────────────────────────────────────────────────┐
│                          Client Applications                         │
│                    (REST API / WebSocket / SDK)                      │
└──────────────────────────────┬──────────────────────────────────────┘
                               │
                               ▼
┌─────────────────────────────────────────────────────────────────────┐
│                         Orchestrator (Rust)                          │
│  ┌──────────────┐  ┌──────────────┐  ┌──────────────┐              │
│  │   HTTP API   │  │  WebSocket   │  │     Auth     │              │
│  │   (axum)     │  │     API      │  │   (API Key)  │              │
│  └──────┬───────┘  └──────┬───────┘  └──────────────┘              │
│         │                 │                                          │
│         ▼                 ▼                                          │
│  ┌─────────────────────────────────────────────────────────────┐   │
│  │                       Scheduler                              │   │
│  │  • Job queuing         • Sandbox allocation                  │   │
│  │  • Concurrency limits  • Tenant isolation                    │   │
│  └─────────────────────────────┬───────────────────────────────┘   │
│                                │                                     │
│                                ▼                                     │
│  ┌─────────────────────────────────────────────────────────────┐   │
│  │                      VM Manager                              │   │
│  │  • Lifecycle management  • Resource allocation               │   │
│  │  • Health monitoring     • Cleanup                           │   │
│  └─────────────────────────────┬───────────────────────────────┘   │
│                                │                                     │
│                                ▼                                     │
│  ┌─────────────────────────────────────────────────────────────┐   │
│  │              Firecracker Backend (vm-backend-firecracker)    │   │
│  │  • VM spawning           • VSOCK communication               │   │
│  │  • Firecracker API       • Process management                │   │
│  └─────────────────────────────┬───────────────────────────────┘   │
└────────────────────────────────┼────────────────────────────────────┘
                                 │
                                 ▼
┌─────────────────────────────────────────────────────────────────────┐
│                    Firecracker Micro-VMs (Linux KVM)                 │
│                                                                      │
│  ┌─────────────────┐  ┌─────────────────┐  ┌─────────────────┐     │
│  │   Sandbox VM 1  │  │   Sandbox VM 2  │  │   Sandbox VM N  │     │
│  │ ┌─────────────┐ │  │ ┌─────────────┐ │  │ ┌─────────────┐ │     │
│  │ │   Agent     │ │  │ │   Agent     │ │  │ │   Agent     │ │     │
│  │ │  (Python)   │ │  │ │  (Python)   │ │  │ │  (Python)   │ │     │
│  │ └─────────────┘ │  │ └─────────────┘ │  │ └─────────────┘ │     │
│  │ • Python 3     │  │ • Python 3     │  │ • Python 3     │     │
│  │ • pip          │  │ • pip          │  │ • pip          │     │
│  │ • VSOCK        │  │ • VSOCK        │  │ • VSOCK        │     │
│  └─────────────────┘  └─────────────────┘  └─────────────────┘     │
└─────────────────────────────────────────────────────────────────────┘
```

## Features

- **Micro-VM Isolation**: Each sandbox runs in its own Firecracker micro-VM with hardware-level isolation
- **Multi-tenant Support**: API key authentication with per-tenant resource limits
- **Resource Limiting**: CPU, memory, and execution timeout controls
- **Sandbox Reuse**: Warm VMs for faster subsequent executions
- **WebSocket Streaming**: Real-time log streaming via WebSocket
- **Multiple Languages**: Python, Node.js, Shell, and custom interpreters
- **Dependency Installation**: pip packages for Python, npm for Node.js
- **Persistence**: SQLite or PostgreSQL for state management
- **Production Ready**: Designed for jailer support, health monitoring, and graceful shutdown

## Prerequisites

### Hardware Requirements

- Linux host with KVM support
- x86_64 architecture
- At least 2GB RAM (more for multiple VMs)
- SSD recommended for better I/O performance

### Software Requirements

- Rust 1.70+ (stable)
- Firecracker 1.0+
- Linux kernel 5.10+ with KVM enabled
- Python 3.8+ (for the client and building rootfs)

### Check KVM Support

```bash
# Check if KVM is available
ls -la /dev/kvm

# If not present, load the module
sudo modprobe kvm
sudo modprobe kvm_intel  # or kvm_amd
```

## Installation

### 1. Clone and Build

```bash
git clone https://github.com/your-org/sandbox-orchestrator.git
cd sandbox-orchestrator

# Build in release mode
cargo build --release

# The binary will be at target/release/sandbox-orchestrator
```

### 2. Install Firecracker

```bash
# Download latest Firecracker release
FIRECRACKER_VERSION="1.5.0"
curl -L -o firecracker.tgz \
  https://github.com/firecracker-microvm/firecracker/releases/download/v${FIRECRACKER_VERSION}/firecracker-v${FIRECRACKER_VERSION}-x86_64.tgz

tar xzf firecracker.tgz
sudo mv release-v${FIRECRACKER_VERSION}-x86_64/firecracker-v${FIRECRACKER_VERSION}-x86_64 /usr/bin/firecracker
sudo mv release-v${FIRECRACKER_VERSION}-x86_64/jailer-v${FIRECRACKER_VERSION}-x86_64 /usr/bin/jailer
sudo chmod +x /usr/bin/firecracker /usr/bin/jailer
```

### 3. Build Kernel Image

You need a Linux kernel compiled for Firecracker:

```bash
# Option 1: Download pre-built kernel
curl -L -o vmlinux https://s3.amazonaws.com/spec.ccfc.min/img/quickstart_guide/x86_64/kernels/vmlinux.bin

# Option 2: Build from source
git clone https://github.com/torvalds/linux.git --depth 1 --branch v5.10
cd linux

# Use Firecracker's recommended config
curl -o .config https://raw.githubusercontent.com/firecracker-microvm/firecracker/main/resources/guest_configs/microvm-kernel-x86_64-5.10.config

make vmlinux -j$(nproc)
cp vmlinux /var/lib/sandbox-orchestrator/vmlinux
```

### 4. Build Root Filesystem

Create an ext4 filesystem image with Python and the agent:

```bash
# Create a 1GB sparse file
dd if=/dev/zero of=rootfs.ext4 bs=1M count=1024

# Create ext4 filesystem
mkfs.ext4 rootfs.ext4

# Mount and populate
sudo mkdir -p /mnt/rootfs
sudo mount rootfs.ext4 /mnt/rootfs

# Install Alpine Linux base system
sudo apk --arch x86_64 -X http://dl-cdn.alpinelinux.org/alpine/v3.18/main \
  --root /mnt/rootfs --initdb add alpine-base python3 py3-pip

# Copy the agent
sudo cp agent/sandbox-agent.py /mnt/rootfs/usr/local/bin/
sudo chmod +x /mnt/rootfs/usr/local/bin/sandbox-agent.py

# Create init script to start agent on boot
sudo cat > /mnt/rootfs/etc/init.d/sandbox-agent << 'EOF'
#!/sbin/openrc-run
name="sandbox-agent"
command="/usr/local/bin/sandbox-agent.py"
command_background=true
pidfile="/run/${RC_SVCNAME}.pid"
EOF
sudo chmod +x /mnt/rootfs/etc/init.d/sandbox-agent
sudo ln -s /etc/init.d/sandbox-agent /mnt/rootfs/etc/runlevels/default/

# Unmount
sudo umount /mnt/rootfs

# Move to final location
sudo mkdir -p /var/lib/sandbox-orchestrator
sudo mv rootfs.ext4 /var/lib/sandbox-orchestrator/
```

**Alternative: Using Docker to build rootfs**

```bash
# Create a Dockerfile
cat > Dockerfile.rootfs << 'EOF'
FROM alpine:3.18

RUN apk add --no-cache python3 py3-pip bash

COPY agent/sandbox-agent.py /usr/local/bin/
RUN chmod +x /usr/local/bin/sandbox-agent.py

# Create directories
RUN mkdir -p /var/cache/pip /wheels /var/log

# Set agent to run on boot
RUN echo '#!/bin/sh' > /init && \
    echo '/usr/local/bin/sandbox-agent.py' >> /init && \
    chmod +x /init
EOF

# Build and export
docker build -t sandbox-rootfs -f Dockerfile.rootfs .
docker export $(docker create sandbox-rootfs) | \
  sudo dd of=/var/lib/sandbox-orchestrator/rootfs.ext4 bs=1M
```

### 5. Configure the Orchestrator

```bash
# Create config directory
sudo mkdir -p /etc/sandbox-orchestrator

# Copy and edit config
cp sandbox-orchestrator.toml /etc/sandbox-orchestrator/config.toml

# Edit paths to match your setup
sudo vim /etc/sandbox-orchestrator/config.toml
```

### 6. Create State Directory

```bash
sudo mkdir -p /var/lib/sandbox-orchestrator/vms
sudo chown $(whoami):$(whoami) /var/lib/sandbox-orchestrator/vms
```

## Running

### Development Mode

```bash
# Create a test tenant and start the server
cargo run -p orchestrator -- --create-test-tenant

# Or with custom config
cargo run -p orchestrator -- --config sandbox-orchestrator.toml --port 8080
```

### Production Mode

```bash
# Run the release binary
./target/release/sandbox-orchestrator --config /etc/sandbox-orchestrator/config.toml
```

### Using Environment Variables

```bash
export SANDBOX_HTTP__PORT=9000
export SANDBOX_DB__URL="postgres://user:pass@localhost/sandbox"
export SANDBOX_LOGGING__LEVEL=debug

./target/release/sandbox-orchestrator
```

### Systemd Service

```bash
# Create service file
sudo cat > /etc/systemd/system/sandbox-orchestrator.service << 'EOF'
[Unit]
Description=Sandbox Orchestrator
After=network.target

[Service]
Type=simple
User=sandbox
Group=sandbox
ExecStart=/usr/local/bin/sandbox-orchestrator --config /etc/sandbox-orchestrator/config.toml
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF

sudo systemctl daemon-reload
sudo systemctl enable sandbox-orchestrator
sudo systemctl start sandbox-orchestrator
```

## API Usage

### Authentication

All API requests (except `/health`) require an API key:

```bash
curl -H "X-API-Key: sk_test_development_key_12345" http://localhost:8080/v1/sandboxes
```

### Create a Sandbox

```bash
curl -X POST http://localhost:8080/v1/sandboxes \
  -H "X-API-Key: sk_test_development_key_12345" \
  -H "Content-Type: application/json" \
  -d '{
    "language": "python",
    "resource_limits": {
      "memory_mb": 128,
      "cpu_cores": 1.0,
      "timeout_ms": 30000
    }
  }'
```

### Submit a Job

```bash
curl -X POST http://localhost:8080/v1/jobs \
  -H "X-API-Key: sk_test_development_key_12345" \
  -H "Content-Type: application/json" \
  -d '{
    "language": "python",
    "code": "print(1 + 2)",
    "deps": [],
    "resource_limits": {
      "timeout_ms": 10000
    }
  }'
```

### Execute Code Synchronously

```bash
curl -X POST http://localhost:8080/v1/execute \
  -H "X-API-Key: sk_test_development_key_12345" \
  -H "Content-Type: application/json" \
  -d '{
    "language": "python",
    "code": "import sys; print(sys.version)",
    "deps": []
  }'
```

### Get Job Result

```bash
curl http://localhost:8080/v1/jobs/{job_id} \
  -H "X-API-Key: sk_test_development_key_12345"
```

### WebSocket Log Streaming

```javascript
const ws = new WebSocket('ws://localhost:8080/v1/jobs/{job_id}/logs/ws');
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data);
  console.log(msg);
};
```

### Python Client

```bash
# Using the example client
python examples/simple_client.py \
  --api-key sk_test_development_key_12345 \
  --code "print('Hello, World!')"

# Synchronous execution
python examples/simple_client.py \
  --api-key sk_test_development_key_12345 \
  --code "import math; print(math.pi)" \
  --sync

# With dependencies
python examples/simple_client.py \
  --api-key sk_test_development_key_12345 \
  --code "import requests; print(requests.get('https://httpbin.org/ip').json())" \
  --deps requests \
  --sync
```

## API Reference

### Endpoints

| Method | Path | Description |
|--------|------|-------------|
| GET | `/health` | Health check |
| POST | `/v1/sandboxes` | Create sandbox |
| GET | `/v1/sandboxes` | List sandboxes |
| GET | `/v1/sandboxes/{id}` | Get sandbox |
| DELETE | `/v1/sandboxes/{id}` | Delete sandbox |
| POST | `/v1/jobs` | Submit job |
| GET | `/v1/jobs` | List jobs |
| GET | `/v1/jobs/{id}` | Get job |
| POST | `/v1/jobs/{id}/cancel` | Cancel job |
| POST | `/v1/execute` | Sync execution |
| WS | `/v1/jobs/{id}/logs/ws` | Log stream |
| WS | `/v1/ws` | General stream |
| GET | `/v1/stats` | Statistics |

### Response Codes

| Code | Description |
|------|-------------|
| 200 | Success |
| 201 | Created |
| 202 | Accepted (async job) |
| 204 | No Content |
| 400 | Bad Request |
| 401 | Unauthorized |
| 403 | Forbidden |
| 404 | Not Found |
| 409 | Conflict |
| 429 | Rate Limited |
| 500 | Internal Error |
| 504 | Timeout |

## Testing

### Unit Tests

```bash
cargo test
```

### Integration Tests

Integration tests require Firecracker and VM images:

```bash
# Set environment
export SANDBOX_TEST_KERNEL=/var/lib/sandbox-orchestrator/vmlinux
export SANDBOX_TEST_ROOTFS=/var/lib/sandbox-orchestrator/rootfs.ext4
export SANDBOX_TEST_FIRECRACKER=/usr/bin/firecracker

# Run integration tests
cargo test --test integration -- --ignored
```

## Security Considerations

### Production Recommendations

1. **Use Jailer**: Enable jailer for additional isolation:
   ```toml
   [paths]
   jailer_binary = "/usr/bin/jailer"
   ```

2. **Network Isolation**: Use separate network namespaces for VMs

3. **Cgroups**: Configure cgroups for resource limits:
   ```bash
   sudo cgcreate -g cpu,memory:sandbox
   sudo cgset -r cpu.cfs_quota_us=100000 sandbox
   sudo cgset -r memory.limit_in_bytes=2G sandbox
   ```

4. **Seccomp**: Firecracker applies seccomp filters by default

5. **API Security**:
   - Use HTTPS in production
   - Rotate API keys regularly
   - Implement rate limiting at load balancer

6. **Resource Limits**: Set appropriate limits to prevent DoS:
   ```toml
   [limits]
   max_memory_mb = 1024
   max_timeout_ms = 60000

   [tenant]
   max_sandboxes = 5
   max_concurrency = 3
   ```

## Troubleshooting

### Common Issues

**KVM not available**
```bash
# Check KVM
ls -la /dev/kvm

# Fix permissions
sudo chmod 666 /dev/kvm
# Or add user to kvm group
sudo usermod -aG kvm $(whoami)
```

**Firecracker permission denied**
```bash
# Check capabilities
sudo setcap cap_net_admin,cap_sys_admin+ep /usr/bin/firecracker
```

**VSOCK connection failed**
```bash
# Check kernel modules
lsmod | grep vsock
sudo modprobe vhost_vsock
```

**Sandbox creation timeout**
```bash
# Check Firecracker logs
tail -f /var/lib/sandbox-orchestrator/vms/*/firecracker.log

# Increase timeout in config
agent_ready_timeout = 60
```

## Future Improvements

- [ ] VM Snapshots for faster cold starts
- [ ] Multi-region deployment
- [ ] Metrics and monitoring (Prometheus)
- [ ] Better vsock protocol (streaming, multiplexing)
- [ ] GPU support
- [ ] Custom rootfs per language
- [ ] Webhook notifications
- [ ] SDK for various languages

## License

MIT License - see LICENSE file.

## Contributing

Contributions are welcome! Please read CONTRIBUTING.md for guidelines.
