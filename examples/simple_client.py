#!/usr/bin/env python3
"""
Simple client for the Sandbox Orchestrator API.

This example demonstrates how to:
1. Create a sandbox
2. Submit a job
3. Get job results
4. Clean up resources

Usage:
    python simple_client.py --api-key sk_test_development_key_12345

Environment variables:
    SANDBOX_API_URL: Base URL of the orchestrator (default: http://localhost:8080)
    SANDBOX_API_KEY: API key for authentication
"""

import argparse
import json
import os
import sys
import time
from typing import Optional, Dict, Any
import urllib.request
import urllib.error

# Default configuration
DEFAULT_API_URL = "http://localhost:8080"


class SandboxClient:
    """Client for the Sandbox Orchestrator API."""

    def __init__(self, api_url: str, api_key: str):
        self.api_url = api_url.rstrip('/')
        self.api_key = api_key
        self.headers = {
            'X-API-Key': api_key,
            'Content-Type': 'application/json',
            'Accept': 'application/json',
        }

    def _request(
        self,
        method: str,
        path: str,
        data: Optional[Dict[str, Any]] = None,
    ) -> Dict[str, Any]:
        """Make an HTTP request to the API."""
        url = f"{self.api_url}{path}"

        body = json.dumps(data).encode() if data else None

        request = urllib.request.Request(
            url,
            data=body,
            headers=self.headers,
            method=method,
        )

        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                if response.status == 204:
                    return {}
                return json.loads(response.read().decode())
        except urllib.error.HTTPError as e:
            error_body = e.read().decode()
            try:
                error = json.loads(error_body)
                raise Exception(f"API Error ({e.code}): {error.get('message', error_body)}")
            except json.JSONDecodeError:
                raise Exception(f"API Error ({e.code}): {error_body}")

    def health_check(self) -> Dict[str, Any]:
        """Check API health."""
        return self._request('GET', '/health')

    def create_sandbox(
        self,
        language: str = 'python',
        memory_mb: int = 128,
        cpu_cores: float = 1.0,
        timeout_ms: int = 30000,
    ) -> Dict[str, Any]:
        """Create a new sandbox."""
        return self._request('POST', '/v1/sandboxes', {
            'language': language,
            'resource_limits': {
                'memory_mb': memory_mb,
                'cpu_cores': cpu_cores,
                'timeout_ms': timeout_ms,
            }
        })

    def list_sandboxes(self) -> list:
        """List all sandboxes."""
        return self._request('GET', '/v1/sandboxes')

    def get_sandbox(self, sandbox_id: str) -> Dict[str, Any]:
        """Get sandbox details."""
        return self._request('GET', f'/v1/sandboxes/{sandbox_id}')

    def delete_sandbox(self, sandbox_id: str) -> None:
        """Delete a sandbox."""
        self._request('DELETE', f'/v1/sandboxes/{sandbox_id}')

    def submit_job(
        self,
        code: str,
        language: str = 'python',
        deps: list = None,
        sandbox_id: Optional[str] = None,
        timeout_ms: int = 30000,
    ) -> Dict[str, Any]:
        """Submit a job for execution."""
        data = {
            'language': language,
            'code': code,
            'deps': deps or [],
            'resource_limits': {
                'timeout_ms': timeout_ms,
            }
        }
        if sandbox_id:
            data['sandbox_id'] = sandbox_id

        return self._request('POST', '/v1/jobs', data)

    def get_job(self, job_id: str) -> Dict[str, Any]:
        """Get job status and result."""
        return self._request('GET', f'/v1/jobs/{job_id}')

    def execute(
        self,
        code: str,
        language: str = 'python',
        deps: list = None,
        sandbox_id: Optional[str] = None,
        timeout_ms: int = 30000,
    ) -> Dict[str, Any]:
        """Execute code synchronously."""
        data = {
            'language': language,
            'code': code,
            'deps': deps or [],
            'resource_limits': {
                'timeout_ms': timeout_ms,
            }
        }
        if sandbox_id:
            data['sandbox_id'] = sandbox_id

        return self._request('POST', '/v1/execute', data)

    def wait_for_job(
        self,
        job_id: str,
        timeout: int = 60,
        poll_interval: float = 0.5,
    ) -> Dict[str, Any]:
        """Wait for a job to complete."""
        start_time = time.time()

        while time.time() - start_time < timeout:
            job = self.get_job(job_id)

            if job['status'] in ['completed', 'failed', 'cancelled']:
                return job

            time.sleep(poll_interval)

        raise TimeoutError(f"Job {job_id} did not complete within {timeout} seconds")


def main():
    parser = argparse.ArgumentParser(description='Sandbox Orchestrator Client')
    parser.add_argument(
        '--api-url',
        default=os.environ.get('SANDBOX_API_URL', DEFAULT_API_URL),
        help='API URL',
    )
    parser.add_argument(
        '--api-key',
        default=os.environ.get('SANDBOX_API_KEY'),
        help='API key',
    )
    parser.add_argument(
        '--code',
        default="print('Hello from sandbox!')",
        help='Code to execute',
    )
    parser.add_argument(
        '--language',
        default='python',
        help='Language (python, node, shell)',
    )
    parser.add_argument(
        '--deps',
        nargs='*',
        default=[],
        help='Dependencies to install',
    )
    parser.add_argument(
        '--sync',
        action='store_true',
        help='Use synchronous execution',
    )

    args = parser.parse_args()

    if not args.api_key:
        print("Error: API key required. Use --api-key or SANDBOX_API_KEY env var")
        sys.exit(1)

    client = SandboxClient(args.api_url, args.api_key)

    # Check health
    print("Checking API health...")
    try:
        health = client.health_check()
        print(f"  Status: {health['status']}")
        print(f"  Version: {health['version']}")
        print(f"  Active sandboxes: {health['active_sandboxes']}")
    except Exception as e:
        print(f"Error: {e}")
        sys.exit(1)

    print()

    if args.sync:
        # Synchronous execution
        print(f"Executing code synchronously ({args.language})...")
        print(f"Code: {args.code[:50]}..." if len(args.code) > 50 else f"Code: {args.code}")

        try:
            result = client.execute(
                code=args.code,
                language=args.language,
                deps=args.deps,
            )

            print()
            print("=== Result ===")
            print(f"Exit code: {result['exit_code']}")
            print(f"Duration: {result['duration_ms']}ms")
            print(f"Succeeded: {result['succeeded']}")

            if result['stdout']:
                print("\n--- stdout ---")
                print(result['stdout'])

            if result['stderr']:
                print("\n--- stderr ---")
                print(result['stderr'])

        except Exception as e:
            print(f"Error: {e}")
            sys.exit(1)

    else:
        # Asynchronous execution
        print(f"Submitting job ({args.language})...")
        print(f"Code: {args.code[:50]}..." if len(args.code) > 50 else f"Code: {args.code}")

        try:
            # Submit job
            response = client.submit_job(
                code=args.code,
                language=args.language,
                deps=args.deps,
            )

            job_id = response['job_id']
            sandbox_id = response['sandbox_id']

            print(f"  Job ID: {job_id}")
            print(f"  Sandbox ID: {sandbox_id}")
            print(f"  Status: {response['status']}")

            # Wait for completion
            print("\nWaiting for job to complete...")
            job = client.wait_for_job(job_id)

            print()
            print("=== Result ===")
            print(f"Status: {job['status']}")

            if job.get('result'):
                result = job['result']
                print(f"Exit code: {result['exit_code']}")
                print(f"Duration: {result['duration_ms']}ms")
                print(f"Succeeded: {result['succeeded']}")

                if result['stdout']:
                    print("\n--- stdout ---")
                    print(result['stdout'])

                if result['stderr']:
                    print("\n--- stderr ---")
                    print(result['stderr'])

        except Exception as e:
            print(f"Error: {e}")
            sys.exit(1)


def example_sandbox_reuse():
    """Example: Reusing a sandbox for multiple jobs."""
    api_key = os.environ.get('SANDBOX_API_KEY', 'sk_test_development_key_12345')
    client = SandboxClient(DEFAULT_API_URL, api_key)

    print("Creating sandbox...")
    sandbox = client.create_sandbox(language='python')
    sandbox_id = sandbox['sandbox_id']
    print(f"Created sandbox: {sandbox_id}")

    try:
        # Run multiple jobs on the same sandbox
        codes = [
            "import sys; print(f'Python {sys.version}')",
            "x = 1 + 2; print(f'Result: {x}')",
            "import os; print(f'PID: {os.getpid()}')",
        ]

        for i, code in enumerate(codes):
            print(f"\nJob {i+1}: {code}")
            result = client.execute(code=code, sandbox_id=sandbox_id)
            print(f"  Output: {result['stdout'].strip()}")
            print(f"  Duration: {result['duration_ms']}ms")

    finally:
        print(f"\nDeleting sandbox {sandbox_id}...")
        client.delete_sandbox(sandbox_id)
        print("Done!")


def example_with_dependencies():
    """Example: Running code with pip dependencies."""
    api_key = os.environ.get('SANDBOX_API_KEY', 'sk_test_development_key_12345')
    client = SandboxClient(DEFAULT_API_URL, api_key)

    code = """
import requests
response = requests.get('https://httpbin.org/json')
print(response.json())
"""

    print("Executing code with 'requests' dependency...")
    result = client.execute(
        code=code,
        language='python',
        deps=['requests'],
        timeout_ms=60000,  # Longer timeout for pip install
    )

    print(f"Exit code: {result['exit_code']}")
    print(f"Output: {result['stdout']}")


if __name__ == '__main__':
    main()
