#!/usr/bin/env python3
"""
Sandbox Agent - Runs inside Firecracker micro-VMs to execute code.

This agent listens on a VSOCK port for job requests from the host,
executes the requested code, and returns the results.

Protocol:
- Uses a simple framed protocol over VSOCK
- Frame format: [1 byte type][4 bytes length (big-endian)][payload]
- Message types:
  - 1: JobRequest (host -> guest)
  - 2: JobResult (guest -> host)
  - 3: Ping (host -> guest)
  - 4: Pong (guest -> host)
  - 255: Error (guest -> host)
"""

import json
import logging
import os
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass
from enum import IntEnum
from typing import Optional, Dict, Any, List

# Configure logging
logging.basicConfig(
    level=logging.INFO,
    format='%(asctime)s - %(levelname)s - %(message)s',
    handlers=[
        logging.StreamHandler(sys.stdout),
        logging.FileHandler('/var/log/sandbox-agent.log'),
    ]
)
logger = logging.getLogger(__name__)

# Constants
VSOCK_PORT = 5000
VSOCK_CID_ANY = -1  # VMADDR_CID_ANY
VSOCK_CID_HOST = 2  # VMADDR_CID_HOST

# Pip cache directory
PIP_CACHE_DIR = '/var/cache/pip'
WHEELS_DIR = '/wheels'


class MessageType(IntEnum):
    """Message types for the VSOCK protocol."""
    JOB_REQUEST = 1
    JOB_RESULT = 2
    PING = 3
    PONG = 4
    ERROR = 255


@dataclass
class JobRequest:
    """Job execution request from host."""
    job_id: str
    language: str
    code: str
    deps: List[str]
    limits: Dict[str, Any]

    @classmethod
    def from_json(cls, data: Dict[str, Any]) -> 'JobRequest':
        return cls(
            job_id=data['job_id'],
            language=data['language'],
            code=data['code'],
            deps=data.get('deps', []),
            limits=data.get('limits', {}),
        )


@dataclass
class JobResult:
    """Job execution result."""
    job_id: str
    exit_code: int
    stdout: str
    stderr: str
    duration_ms: int

    def to_json(self) -> Dict[str, Any]:
        return {
            'job_id': self.job_id,
            'exit_code': self.exit_code,
            'stdout': self.stdout,
            'stderr': self.stderr,
            'duration_ms': self.duration_ms,
        }


class VsockFrame:
    """Handle framing for VSOCK messages."""

    @staticmethod
    def encode(msg_type: MessageType, payload: bytes) -> bytes:
        """Encode a message into a frame."""
        length = len(payload)
        header = struct.pack('>BI', msg_type.value, length)
        return header + payload

    @staticmethod
    def decode_header(data: bytes) -> tuple[MessageType, int]:
        """Decode a frame header."""
        if len(data) < 5:
            raise ValueError("Header too short")
        msg_type, length = struct.unpack('>BI', data[:5])
        return MessageType(msg_type), length

    @staticmethod
    def recv_frame(sock: socket.socket) -> tuple[MessageType, bytes]:
        """Receive a complete frame from a socket."""
        # Read header
        header = b''
        while len(header) < 5:
            try:
                chunk = sock.recv(5 - len(header))
                logger.debug(f"recv_frame: got {len(chunk) if chunk else 0} bytes, header so far: {header.hex() if header else 'empty'}")
                if not chunk:
                    raise ConnectionError("Connection closed (recv returned empty)")
                header += chunk
            except OSError as e:
                logger.error(f"recv_frame OSError during header read: {e}, header so far: {header.hex() if header else 'empty'}")
                raise

        logger.debug(f"recv_frame: full header: {header.hex()}")
        msg_type, length = VsockFrame.decode_header(header)
        logger.debug(f"recv_frame: msg_type={msg_type}, payload_length={length}")

        # Read payload
        payload = b''
        while len(payload) < length:
            try:
                chunk = sock.recv(min(4096, length - len(payload)))
                if not chunk:
                    raise ConnectionError("Connection closed during payload read")
                payload += chunk
            except OSError as e:
                logger.error(f"recv_frame OSError during payload read: {e}")
                raise

        return msg_type, payload


class CodeExecutor:
    """Execute code in various languages."""

    def __init__(self):
        self.executors = {
            'python': self._execute_python,
            'node': self._execute_node,
            'shell': self._execute_shell,
        }

    def execute(self, request: JobRequest) -> JobResult:
        """Execute a job request."""
        start_time = time.time()

        try:
            # Install dependencies
            if request.deps:
                self._install_deps(request.language, request.deps)

            # Get executor
            executor = self.executors.get(request.language)
            if not executor:
                # Try custom language
                if request.language.startswith('custom:'):
                    executor = self._execute_custom
                else:
                    return JobResult(
                        job_id=request.job_id,
                        exit_code=-1,
                        stdout='',
                        stderr=f'Unsupported language: {request.language}',
                        duration_ms=0,
                    )

            # Execute
            timeout_ms = request.limits.get('timeout_ms', 30000)
            timeout_sec = timeout_ms / 1000

            exit_code, stdout, stderr = executor(request, timeout_sec)

            duration_ms = int((time.time() - start_time) * 1000)

            return JobResult(
                job_id=request.job_id,
                exit_code=exit_code,
                stdout=stdout,
                stderr=stderr,
                duration_ms=duration_ms,
            )

        except subprocess.TimeoutExpired as e:
            duration_ms = int((time.time() - start_time) * 1000)
            return JobResult(
                job_id=request.job_id,
                exit_code=-999,  # Timeout exit code
                stdout=e.stdout.decode() if e.stdout else '',
                stderr=e.stderr.decode() if e.stderr else 'Execution timed out',
                duration_ms=duration_ms,
            )
        except Exception as e:
            logger.exception("Error executing job")
            duration_ms = int((time.time() - start_time) * 1000)
            return JobResult(
                job_id=request.job_id,
                exit_code=-1,
                stdout='',
                stderr=str(e),
                duration_ms=duration_ms,
            )

    def _install_deps(self, language: str, deps: List[str]):
        """Install dependencies for the given language."""
        if language == 'python' and deps:
            logger.info(f"Installing Python dependencies: {deps}")
            cmd = [
                'pip3', 'install',
                '--cache-dir', PIP_CACHE_DIR,
                '--quiet',
            ] + deps

            result = subprocess.run(
                cmd,
                capture_output=True,
                timeout=120,  # 2 minute timeout for deps
            )

            if result.returncode != 0:
                raise RuntimeError(
                    f"Failed to install dependencies: {result.stderr.decode()}"
                )

        elif language == 'node' and deps:
            logger.info(f"Installing Node dependencies: {deps}")
            # For Node, we'd use npm install
            # This is simplified for demonstration
            pass

    def _execute_python(self, request: JobRequest, timeout: float) -> tuple[int, str, str]:
        """Execute Python code."""
        # Write code to temp file
        with tempfile.NamedTemporaryFile(
            mode='w',
            suffix='.py',
            delete=False
        ) as f:
            f.write(request.code)
            script_path = f.name

        try:
            result = subprocess.run(
                ['python3', script_path],
                capture_output=True,
                timeout=timeout,
            )
            return (
                result.returncode,
                result.stdout.decode(errors='replace'),
                result.stderr.decode(errors='replace'),
            )
        finally:
            os.unlink(script_path)

    def _execute_node(self, request: JobRequest, timeout: float) -> tuple[int, str, str]:
        """Execute Node.js code."""
        with tempfile.NamedTemporaryFile(
            mode='w',
            suffix='.js',
            delete=False
        ) as f:
            f.write(request.code)
            script_path = f.name

        try:
            result = subprocess.run(
                ['node', script_path],
                capture_output=True,
                timeout=timeout,
            )
            return (
                result.returncode,
                result.stdout.decode(errors='replace'),
                result.stderr.decode(errors='replace'),
            )
        finally:
            os.unlink(script_path)

    def _execute_shell(self, request: JobRequest, timeout: float) -> tuple[int, str, str]:
        """Execute shell code."""
        result = subprocess.run(
            ['sh', '-c', request.code],
            capture_output=True,
            timeout=timeout,
        )
        return (
            result.returncode,
            result.stdout.decode(errors='replace'),
            result.stderr.decode(errors='replace'),
        )

    def _execute_custom(self, request: JobRequest, timeout: float) -> tuple[int, str, str]:
        """Execute code with a custom interpreter."""
        # Parse interpreter from language field (e.g., "custom:ruby")
        parts = request.language.split(':', 1)
        if len(parts) != 2:
            return -1, '', f'Invalid custom language: {request.language}'

        interpreter = parts[1]

        with tempfile.NamedTemporaryFile(
            mode='w',
            delete=False
        ) as f:
            f.write(request.code)
            script_path = f.name

        try:
            result = subprocess.run(
                [interpreter, script_path],
                capture_output=True,
                timeout=timeout,
            )
            return (
                result.returncode,
                result.stdout.decode(errors='replace'),
                result.stderr.decode(errors='replace'),
            )
        finally:
            os.unlink(script_path)


class SandboxAgent:
    """Main agent that listens for job requests over VSOCK."""

    def __init__(self, port: int = VSOCK_PORT):
        self.port = port
        self.executor = CodeExecutor()
        self.running = True

    def start(self):
        """Start the agent."""
        logger.info(f"Starting Sandbox Agent on VSOCK port {self.port}")

        # Create VSOCK socket
        sock = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)

        # Bind to any CID (guest side)
        sock.bind((VSOCK_CID_ANY, self.port))
        sock.listen(5)

        logger.info("Agent ready and listening")

        # Setup signal handlers
        signal.signal(signal.SIGTERM, self._signal_handler)
        signal.signal(signal.SIGINT, self._signal_handler)

        while self.running:
            try:
                sock.settimeout(1.0)  # Check running flag periodically
                try:
                    conn, addr = sock.accept()
                except socket.timeout:
                    continue

                logger.info(f"Connection from CID {addr[0]}")

                # Handle connection in a thread
                thread = threading.Thread(
                    target=self._handle_connection,
                    args=(conn,),
                    daemon=True,
                )
                thread.start()

            except Exception as e:
                if self.running:
                    logger.exception("Error accepting connection")

        sock.close()
        logger.info("Agent stopped")

    def _signal_handler(self, signum, frame):
        """Handle shutdown signals."""
        logger.info(f"Received signal {signum}, shutting down")
        self.running = False

    def _handle_connection(self, conn: socket.socket):
        """Handle a single connection."""
        try:
            # Set socket options for reliability
            conn.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
            conn.settimeout(30.0)  # 30 second timeout for reads

            # Log the first few bytes to debug protocol issues
            logger.info("Waiting for first frame...")

            while True:
                try:
                    msg_type, payload = VsockFrame.recv_frame(conn)
                    logger.info(f"Received frame: type={msg_type}, payload_len={len(payload)}")
                except ConnectionError as e:
                    logger.info(f"Connection closed: {e}")
                    break
                except socket.timeout:
                    logger.warning("Socket timeout waiting for data")
                    break
                except OSError as e:
                    logger.error(f"OSError in recv_frame: {e}")
                    break

                if msg_type == MessageType.PING:
                    # Respond with pong
                    response = VsockFrame.encode(MessageType.PONG, b'')
                    conn.sendall(response)

                elif msg_type == MessageType.JOB_REQUEST:
                    # Parse and execute job
                    try:
                        data = json.loads(payload.decode())
                        request = JobRequest.from_json(data)

                        logger.info(f"Executing job {request.job_id} ({request.language})")

                        result = self.executor.execute(request)

                        logger.info(
                            f"Job {request.job_id} completed: "
                            f"exit_code={result.exit_code}, "
                            f"duration={result.duration_ms}ms"
                        )

                        # Send result
                        result_json = json.dumps(result.to_json()).encode()
                        response = VsockFrame.encode(MessageType.JOB_RESULT, result_json)
                        conn.sendall(response)

                    except json.JSONDecodeError as e:
                        error_msg = f"Invalid JSON: {e}"
                        logger.error(error_msg)
                        response = VsockFrame.encode(
                            MessageType.ERROR,
                            error_msg.encode()
                        )
                        conn.sendall(response)

                    except Exception as e:
                        error_msg = f"Execution error: {e}"
                        logger.exception(error_msg)
                        response = VsockFrame.encode(
                            MessageType.ERROR,
                            error_msg.encode()
                        )
                        conn.sendall(response)

                else:
                    logger.warning(f"Unknown message type: {msg_type}")

        except Exception as e:
            logger.exception("Error handling connection")
        finally:
            conn.close()


def main():
    """Main entry point."""
    # Ensure directories exist
    os.makedirs(PIP_CACHE_DIR, exist_ok=True)
    os.makedirs(WHEELS_DIR, exist_ok=True)
    os.makedirs('/var/log', exist_ok=True)

    # Start agent
    agent = SandboxAgent()
    agent.start()


if __name__ == '__main__':
    main()
