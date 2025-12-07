#!/bin/bash
# Firecracker Setup Script for WSL2
# Run with: sudo bash setup-firecracker-wsl.sh

set -e

FIRECRACKER_VERSION="1.5.0"
INSTALL_DIR="/opt/firecracker"
STATE_DIR="/var/lib/sandbox-orchestrator"

echo "=== Firecracker Setup for WSL2 ==="
echo ""

# Check if running as root
if [ "$EUID" -ne 0 ]; then
    echo "Please run as root: sudo bash $0"
    exit 1
fi

# Check KVM
echo "[1/6] Checking KVM..."
if [ ! -e /dev/kvm ]; then
    echo "ERROR: /dev/kvm not found. Nested virtualization not enabled."
    echo "Make sure you're on Windows 11 with WSL2."
    exit 1
fi

# Fix KVM permissions
chmod 666 /dev/kvm
echo "KVM permissions fixed"

# Check vhost-vsock
echo "[2/6] Loading vhost_vsock module..."
modprobe vhost_vsock 2>/dev/null || echo "vhost_vsock may not be available in WSL (continuing...)"

# Create directories
echo "[3/6] Creating directories..."
mkdir -p $INSTALL_DIR
mkdir -p $STATE_DIR/vms
mkdir -p $STATE_DIR/images

# Download Firecracker
echo "[4/6] Downloading Firecracker v${FIRECRACKER_VERSION}..."
cd /tmp
if [ ! -f "firecracker-v${FIRECRACKER_VERSION}-x86_64.tgz" ]; then
    curl -L -o firecracker-v${FIRECRACKER_VERSION}-x86_64.tgz \
        https://github.com/firecracker-microvm/firecracker/releases/download/v${FIRECRACKER_VERSION}/firecracker-v${FIRECRACKER_VERSION}-x86_64.tgz
fi

tar xzf firecracker-v${FIRECRACKER_VERSION}-x86_64.tgz
mv release-v${FIRECRACKER_VERSION}-x86_64/firecracker-v${FIRECRACKER_VERSION}-x86_64 $INSTALL_DIR/firecracker
mv release-v${FIRECRACKER_VERSION}-x86_64/jailer-v${FIRECRACKER_VERSION}-x86_64 $INSTALL_DIR/jailer
chmod +x $INSTALL_DIR/firecracker $INSTALL_DIR/jailer
rm -rf release-v${FIRECRACKER_VERSION}-x86_64

# Create symlinks
ln -sf $INSTALL_DIR/firecracker /usr/local/bin/firecracker
ln -sf $INSTALL_DIR/jailer /usr/local/bin/jailer

echo "Firecracker installed: $(firecracker --version)"

# Download kernel and rootfs
echo "[5/6] Downloading kernel and rootfs..."
cd $STATE_DIR/images

if [ ! -f "vmlinux" ]; then
    echo "Downloading kernel..."
    curl -L -o vmlinux https://s3.amazonaws.com/spec.ccfc.min/img/quickstart_guide/x86_64/kernels/vmlinux.bin
fi

if [ ! -f "rootfs.ext4" ]; then
    echo "Downloading rootfs..."
    curl -L -o rootfs.ext4 https://s3.amazonaws.com/spec.ccfc.min/ci-artifacts/disks/x86_64/ubuntu-22.04.ext4
fi

echo "Images downloaded to $STATE_DIR/images"

# Create config for sandbox-orchestrator
echo "[6/6] Creating config..."
cat > $STATE_DIR/config.toml << 'EOF'
[http]
bind = "0.0.0.0"
port = 8080
cors_enabled = true
cors_origins = []

[db]
url = "sqlite:/var/lib/sandbox-orchestrator/orchestrator.db?mode=rwc"
run_migrations = true

[paths]
firecracker_binary = "/usr/local/bin/firecracker"
kernel_image = "/var/lib/sandbox-orchestrator/images/vmlinux"
rootfs_image = "/var/lib/sandbox-orchestrator/images/rootfs.ext4"
state_dir = "/var/lib/sandbox-orchestrator/vms"

[limits]
max_memory_mb = 512
max_cpu = 2.0
max_timeout_ms = 60000
default_memory_mb = 128
default_cpu = 1.0
default_timeout_ms = 30000
sandbox_idle_timeout_secs = 300

[tenant]
max_sandboxes = 10
max_concurrency = 5

[logging]
level = "info"
format = "pretty"
file_line = false
EOF

echo ""
echo "=== Setup Complete ==="
echo ""
echo "Files installed:"
echo "  - Firecracker: /usr/local/bin/firecracker"
echo "  - Kernel: $STATE_DIR/images/vmlinux"
echo "  - Rootfs: $STATE_DIR/images/rootfs.ext4"
echo "  - Config: $STATE_DIR/config.toml"
echo ""
echo "To test Firecracker directly:"
echo "  firecracker --version"
echo ""
echo "To run sandbox-orchestrator:"
echo "  cd /mnt/c/Users/haris/Desktop/personal/e2b/sandbox-orchestrator"
echo "  ./target/release/sandbox-orchestrator --config $STATE_DIR/config.toml --create-test-tenant"
echo ""
