#!/usr/bin/env python3
"""
Firecracker Guest Agent - Listens on VSOCK for job requests.

This agent runs inside the Firecracker VM and executes code sent by the orchestrator.
Communication is via VSOCK (Virtual Socket) which provides a high-performance
communication channel between the host and guest.
"""

import json
import os
import socket
import subprocess
import sys
import tempfile
import time
from typing import Any, Dict, Optional

# VSOCK constants
VSOCK_PORT = 52
AF_VSOCK = 40  # Address family for VSOCK

class GuestAgent:
    """Agent that runs inside the VM and executes jobs."""

    def __init__(self, port: int = VSOCK_PORT):
        self.port = port
        self.socket: Optional[socket.socket] = None

    def start(self):
        """Start listening for connections from the host."""
        print(f"[Agent] Starting on VSOCK port {self.port}", file=sys.stderr)

        # Create VSOCK socket
        self.socket = socket.socket(AF_VSOCK, socket.SOCK_STREAM)
        self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)

        # CID 2 = VMADDR_CID_HOST (connect to host)
        # CID -1 (0xFFFFFFFF) = VMADDR_CID_ANY (listen on any)
        self.socket.bind((socket.VMADDR_CID_ANY, self.port))
        self.socket.listen(5)

        print(f"[Agent] Listening on VSOCK port {self.port}", file=sys.stderr)

        while True:
            try:
                conn, addr = self.socket.accept()
                print(f"[Agent] Connection from {addr}", file=sys.stderr)
                self.handle_connection(conn)
            except Exception as e:
                print(f"[Agent] Error accepting connection: {e}", file=sys.stderr)

    def handle_connection(self, conn: socket.socket):
        """Handle a single connection from the host."""
        try:
            # Read the request
            data = self.recv_message(conn)
            if not data:
                return

            request = json.loads(data)
            print(f"[Agent] Received request: {request.get('type', 'unknown')}", file=sys.stderr)

            # Handle different request types
            if request.get("type") == "ping":
                response = {"type": "pong", "status": "ok"}
            elif request.get("type") == "execute":
                response = self.execute_job(request)
            else:
                response = {"error": f"Unknown request type: {request.get('type')}"}

            # Send response
            self.send_message(conn, json.dumps(response))

        except Exception as e:
            print(f"[Agent] Error handling connection: {e}", file=sys.stderr)
            try:
                self.send_message(conn, json.dumps({"error": str(e)}))
            except:
                pass
        finally:
            conn.close()

    def recv_message(self, conn: socket.socket) -> Optional[str]:
        """Receive a length-prefixed message."""
        # Read 4-byte length prefix
        length_bytes = b""
        while len(length_bytes) < 4:
            chunk = conn.recv(4 - len(length_bytes))
            if not chunk:
                return None
            length_bytes += chunk

        length = int.from_bytes(length_bytes, byteorder="big")

        # Read the message
        data = b""
        while len(data) < length:
            chunk = conn.recv(min(4096, length - len(data)))
            if not chunk:
                return None
            data += chunk

        return data.decode("utf-8")

    def send_message(self, conn: socket.socket, message: str):
        """Send a length-prefixed message."""
        data = message.encode("utf-8")
        length = len(data).to_bytes(4, byteorder="big")
        conn.sendall(length + data)

    def execute_job(self, request: Dict[str, Any]) -> Dict[str, Any]:
        """Execute a job and return the result."""
        job_id = request.get("job_id", "unknown")
        language = request.get("language", "python")
        code = request.get("code", "")
        deps = request.get("deps", [])
        timeout_ms = request.get("timeout_ms", 30000)

        print(f"[Agent] Executing job {job_id} ({language})", file=sys.stderr)

        start_time = time.time()

        try:
            # Install dependencies if needed
            if deps:
                self.install_deps(language, deps)

            # Execute the code
            result = self.run_code(language, code, timeout_ms / 1000)

            duration_ms = int((time.time() - start_time) * 1000)

            return {
                "type": "result",
                "job_id": job_id,
                "exit_code": result["exit_code"],
                "stdout": result["stdout"],
                "stderr": result["stderr"],
                "duration_ms": duration_ms,
            }

        except subprocess.TimeoutExpired:
            return {
                "type": "result",
                "job_id": job_id,
                "exit_code": -1,
                "stdout": "",
                "stderr": "Execution timed out",
                "duration_ms": timeout_ms,
            }
        except Exception as e:
            return {
                "type": "result",
                "job_id": job_id,
                "exit_code": -1,
                "stdout": "",
                "stderr": str(e),
                "duration_ms": int((time.time() - start_time) * 1000),
            }

    def install_deps(self, language: str, deps: list):
        """Install dependencies for the given language."""
        if not deps:
            return

        print(f"[Agent] Installing deps: {deps}", file=sys.stderr)

        if language == "python":
            subprocess.run(
                ["pip", "install", "--quiet"] + deps,
                timeout=120,
                capture_output=True,
            )
        elif language == "node":
            subprocess.run(
                ["npm", "install", "--silent"] + deps,
                timeout=120,
                capture_output=True,
            )

    def run_code(self, language: str, code: str, timeout: float) -> Dict[str, Any]:
        """Run code in the specified language."""
        with tempfile.NamedTemporaryFile(mode="w", suffix=self.get_extension(language), delete=False) as f:
            f.write(code)
            f.flush()
            code_file = f.name

        try:
            cmd = self.get_command(language, code_file)
            result = subprocess.run(
                cmd,
                timeout=timeout,
                capture_output=True,
                text=True,
            )

            return {
                "exit_code": result.returncode,
                "stdout": result.stdout[:1_000_000],  # Limit output size
                "stderr": result.stderr[:1_000_000],
            }
        finally:
            try:
                os.unlink(code_file)
            except:
                pass

    def get_extension(self, language: str) -> str:
        """Get file extension for language."""
        return {
            "python": ".py",
            "node": ".js",
            "shell": ".sh",
        }.get(language, ".txt")

    def get_command(self, language: str, code_file: str) -> list:
        """Get command to run code file."""
        commands = {
            "python": ["python3", code_file],
            "node": ["node", code_file],
            "shell": ["bash", code_file],
        }
        return commands.get(language, ["cat", code_file])


def main():
    """Entry point."""
    print("[Agent] Guest agent starting...", file=sys.stderr)

    # Wait a bit for the system to be ready
    time.sleep(1)

    agent = GuestAgent()
    agent.start()


if __name__ == "__main__":
    main()
