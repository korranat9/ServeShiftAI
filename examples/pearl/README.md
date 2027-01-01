# Optional Pearl idle worker

The operator supplies a reviewed BzMiner binary, a digest verified independently,
a locally available Ubuntu image pinned by digest, Python 3.11+, Docker with the
NVIDIA runtime, and a public mainnet Bitcoin payout address accepted by the
configured pool. Check pool terms and payout compatibility before enabling.
No miner, wallet or image is downloaded. Never provide recovery words or keys.
This example uses the 2Miners Asia Pearl TLS endpoint and a P2WPKH address.

Review [the trust boundary](../../docs/adr/0015-idle-mining.md). Use Linux with
systemd cgroup v2, the system Docker socket and Docker on the service PATH.
Protect the working directory with mode 0700. Save the following as
`worker.json` there with mode 0600, replacing every placeholder.

```json
{
  "binary": "/opt/approved/bzminer",
  "sha256": "<64 lowercase hex characters>",
  "image": "ubuntu@sha256:<64 lowercase hex characters>",
  "address_file": "/private/bitcoin-public-address",
  "state_dir": "/private/pearl",
  "limit_c": 78
}
```

Merge one entry per device into the trusted profiles file while the gateway is
stopped. Use absolute paths. Give all workers the same private state directory
for per-UUID locks, temperature cooldowns and event logs.

```json
{
  "pearl-gpu-0": {
    "executable": "/usr/bin/python3",
    "args": ["-I", "/private/pearl/worker.py"],
    "work_dir": "/private/pearl",
    "port": 0
  }
}
```

Start the gateway. Select live hardware and add a paused process worker with
the matching ID, one fixed GPU UUID, exclusive placement, Interruptible enabled,
one CPU thread, 1024 MiB RAM and at least 1536 MiB VRAM. Start with 30 seconds
of idle delay, 60 seconds of retry delay and 6 seconds of stop timeout.

Administrators can open **Settings → Idle mining** to configure paused workers
and enable or pause individual cards. Existing operator lifecycle controls
also apply. A conflicting AI lease requests release. Pinned models keep their
reservations. Once the model unloads, the idle timer starts again.

A worker starts at or below 65 °C and at least 5 °C below its limit. The limit
can be set between 50 and 80 °C locally (default 78 °C). At the limit the supervisor exits
and prevents a restart for 30 minutes even if the retry interval is shorter.
Missing readings interrupt mining. A single container has a 30-minute lifetime
cap, so configure a positive retry interval for unattended use. Inspect the
per-device JSONL logs for connection, thermal pause, exit and share messages.
Rotate these files as needed. The gateway does not estimate earnings.
