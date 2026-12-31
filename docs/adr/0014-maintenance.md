# 0014 · Owner maintenance

The gateway uses one authenticated command endpoint, `POST /admin/maintenance`.
Every operation requires a named owner's console session. Legacy tokens,
personal API keys and delegated administrators cannot invoke it. The body
contains an action and an optional target. Arbitrary commands, file paths
and URLs are outside the interface.

- `logs` returns the gateway version, managed status and a bounded process-local
  ring of route templates, HTTP statuses and Unix times. It skips successful
  GETs. It never reads the host journal or captures request payloads.
- `list` and `backup` return snapshot names, sizes and last maintenance state.
- `restore` requires an existing local snapshot ID. Restore verifies file hashes,
  copies into an unused directory, clears sessions, saves a safety snapshot
  and retains the prior state directory. Restore trusts the operator's private
  filesystem and can bring older credentials back into use.
- `check` contacts the official GitHub release API only on demand.
- `install` requires the current latest stable version and rejects downgrades.
  The Linux helper checks the published archive SHA-256 before reading its
  specific binary member. A checksum from the same publisher cannot defend
  against a compromised publisher. Host scripts remain under operator control.

Managed mode requires the packaged Linux unit, private helper directory and
configured port. A scheduling gate rejects disruptive changes while requests
or managed workers are active. A separate, unprivileged systemd job performs
the switch after the response, checks health and records the outcome. After
a failed binary switch the existing release helper attempts rollback. A
failed restore health check switches back to the previous data directory.
Neither recovery mechanism replaces backups independent of this machine.

Run `scripts/check.sh` for route access, log privacy, staged upgrade and
rollback tests. Run `python3 tests/dashboard.py` for browser checks.
See [installation and maintenance](../installation.md) for operator steps.
