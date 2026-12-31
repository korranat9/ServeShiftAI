"""Optional Chrome smoke test with its own disposable registry."""

import os
import subprocess

from gateway import API, ADMIN, ROOT, Gateway


if __name__ == "__main__":
    harness = Gateway()
    try:
        harness.setUp()
        subprocess.run(
            ["node", "tests/dashboard.cjs"], cwd=ROOT, check=True, timeout=60,
            env=dict(os.environ, TEST_ADMIN=ADMIN, TEST_API=API, TEST_PORT=str(harness.port)),
        )
        subprocess.run(
            ["node", "tests/identity.cjs"], cwd=ROOT, check=True, timeout=60,
            env=dict(os.environ, TEST_ADMIN=ADMIN, TEST_API=API, TEST_PORT=str(harness.port)),
        )
        harness.fresh()
        subprocess.run(
            ["node", "tests/setup.cjs"], cwd=ROOT, check=True, timeout=60,
            env=dict(os.environ, TEST_PORT=str(harness.port)),
        )
    finally:
        harness.doCleanups()
