#!/bin/bash
# Quick Firecracker test script
# Run in WSL: sudo bash test-firecracker.sh

set -e

# Create temp directory
TEST_DIR="/tmp/firecracker-test"
rm -rf $TEST_DIR
mkdir -p $TEST_DIR
cd $TEST_DIR

echo "=== Quick Firecracker Test ==="

# Ensure KVM is accessible
chmod 666 /dev/kvm

# Get kernel
echo "[1/3] Getting kernel..."
KERNEL="vmlinux-5.10.225"
KERNEL_URL="https://s3.amazonaws.com/spec.ccfc.min/firecracker-ci/v1.11/x86_64/${KERNEL}"
curl -fsSL -o vmlinux $KERNEL_URL
echo "Kernel downloaded: $(ls -la vmlinux)"

# Get rootfs
echo "[2/3] Getting rootfs..."
ROOTFS_URL="https://s3.amazonaws.com/spec.ccfc.min/firecracker-ci/v1.11/x86_64/ubuntu-22.04.ext4"
curl -fsSL -o rootfs.ext4 $ROOTFS_URL
echo "Rootfs downloaded: $(ls -la rootfs.ext4)"

# Create config
echo "[3/3] Creating config..."
cat > config.json << 'EOF'
{
  "boot-source": {
    "kernel_image_path": "./vmlinux",
    "boot_args": "console=ttyS0 reboot=k panic=1 pci=off"
  },
  "drives": [
    {
      "drive_id": "rootfs",
      "path_on_host": "./rootfs.ext4",
      "is_root_device": true,
      "is_read_only": false
    }
  ],
  "machine-config": {
    "vcpu_count": 1,
    "mem_size_mib": 128
  }
}
EOF

echo ""
echo "=== Ready to test! ==="
echo ""
echo "Run this command to start a VM:"
echo "  cd $TEST_DIR"
echo "  rm -f /tmp/firecracker.socket"
echo "  firecracker --api-sock /tmp/firecracker.socket --config-file config.json"
echo ""
echo "This will boot into a minimal Linux shell."
echo "Press Ctrl+C to exit when done."
