#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""
Firecracker Guest Agent - Python 2/3 compatible version.
Listens on VSOCK for job requests.
"""

from __future__ import print_function
import json
import os
import socket
import subprocess
import sys
import tempfile
import time

# VSOCK constants
VSOCK_PORT = 52
AF_VSOCK = 40

class GuestAgent:
    def __init__(self, port=VSOCK_PORT):
        self.port = port
        self.sock = None

    def start(self):
        print("[Agent] Starting on VSOCK port %d" % self.port, file=sys.stderr)

        self.sock = socket.socket(AF_VSOCK, socket.SOCK_STREAM)
        self.sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)

        # VMADDR_CID_ANY = 0xFFFFFFFF = -1
        self.sock.bind((-1, self.port))
        self.sock.listen(5)

        print("[Agent] Listening on VSOCK port %d" % self.port, file=sys.stderr)

        while True:
            try:
                conn, addr = self.sock.accept()
                print("[Agent] Connection from %s" % str(addr), file=sys.stderr)
                self.handle_connection(conn)
            except Exception as e:
                print("[Agent] Error: %s" % str(e), file=sys.stderr)

    def handle_connection(self, conn):
        try:
            data = self.recv_message(conn)
            if not data:
                return

            request = json.loads(data)
            req_type = request.get("type", "unknown")
            print("[Agent] Request: %s" % req_type, file=sys.stderr)

            if req_type == "ping":
                response = {"type": "pong", "status": "ok"}
            elif req_type == "execute":
                response = self.execute_job(request)
            else:
                response = {"error": "Unknown type: %s" % req_type}

            self.send_message(conn, json.dumps(response))

        except Exception as e:
            print("[Agent] Error: %s" % str(e), file=sys.stderr)
            try:
                self.send_message(conn, json.dumps({"error": str(e)}))
            except:
                pass
        finally:
            conn.close()

    def recv_message(self, conn):
        length_bytes = b""
        while len(length_bytes) < 4:
            chunk = conn.recv(4 - len(length_bytes))
            if not chunk:
                return None
            length_bytes += chunk

        length = int(length_bytes.encode('hex'), 16) if sys.version_info[0] < 3 else int.from_bytes(length_bytes, byteorder="big")

        data = b""
        while len(data) < length:
            chunk = conn.recv(min(4096, length - len(data)))
            if not chunk:
                return None
            data += chunk

        return data.decode("utf-8")

    def send_message(self, conn, message):
        data = message.encode("utf-8")
        length = len(data)
        if sys.version_info[0] < 3:
            length_bytes = chr((length >> 24) & 0xFF) + chr((length >> 16) & 0xFF) + chr((length >> 8) & 0xFF) + chr(length & 0xFF)
        else:
            length_bytes = length.to_bytes(4, byteorder="big")
        conn.sendall(length_bytes + data)

    def execute_job(self, request):
        job_id = request.get("job_id", "unknown")
        language = request.get("language", "python")
        code = request.get("code", "")
        timeout_ms = request.get("timeout_ms", 30000)

        print("[Agent] Executing job %s" % job_id, file=sys.stderr)
        start_time = time.time()

        try:
            result = self.run_code(language, code, timeout_ms / 1000.0)
            duration_ms = int((time.time() - start_time) * 1000)

            return {
                "type": "result",
                "job_id": job_id,
                "exit_code": result["exit_code"],
                "stdout": result["stdout"],
                "stderr": result["stderr"],
                "duration_ms": duration_ms,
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

    def run_code(self, language, code, timeout):
        ext = {
            "python": ".py",
            "node": ".js",
            "shell": ".sh",
        }.get(language, ".txt")

        fd, code_file = tempfile.mkstemp(suffix=ext)
        try:
            os.write(fd, code.encode("utf-8"))
            os.close(fd)

            cmd = {
                "python": ["python", code_file],
                "node": ["node", code_file],
                "shell": ["bash", code_file],
            }.get(language, ["cat", code_file])

            proc = subprocess.Popen(
                cmd,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
            stdout, stderr = proc.communicate()

            return {
                "exit_code": proc.returncode,
                "stdout": stdout[:1000000],
                "stderr": stderr[:1000000],
            }
        finally:
            try:
                os.unlink(code_file)
            except:
                pass


def main():
    print("[Agent] Starting...", file=sys.stderr)
    time.sleep(1)
    agent = GuestAgent()
    agent.start()


if __name__ == "__main__":
    main()
