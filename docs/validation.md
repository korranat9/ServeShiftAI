# Validation guide

## Local checks

From the repository root run the following on a Unix development machine.
The Python contract tests require only the standard library. They bind ephemeral
loopback ports, create private temporary registries and clean up their own
foreground children. They never submit work to an existing model, cloud account or GPU. Host sampling may query NVIDIA metrics.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked
python3 tests/gateway.py
```

| Concern | Reproduction | Expected result |
| --- | --- | --- |
| SQLite ownership | registry unit tests | Stale updates and competing writers fail. A reopened store sees the committed revision. |
| Capacity and fairness | runtime admission tests | No partial reservations, no duplicate starts, aging can outrank newer high-priority work. |
| Cancellation | runtime tests and HTTP disconnect case | Queued futures disappear. A dropped stream returns capacity. |
| Cold and warm traffic | concurrent cold-start case | Eight clients and one warm request share one fixture PID and one launch. |
| Service ownership | external HTTP case | The separately started fixture survives gateway shutdown. |
| Readiness | HTTP failure case | Unready fixture returns 503 and releases its slot after exit. |
| Forwarding | concurrent cold-start case | Tool calls, message parts and structured settings pass through. Neither bearer key nor admin environment is forwarded. |

## Optional SDK check

With the [demo running](quickstart.md) on its default port, in the same
environment as the inference token, use an isolated virtual environment.

```sh
python3 -m venv .local/sdk
.local/sdk/bin/python -m pip install openai==2.54.0
.local/sdk/bin/python tests/sdk_smoke.py
```

The script points exclusively at local loopback and disables SDK retries.
It checks both aliases, non-streaming completion and streaming reconstruction.
It does not call a hosted model.

## Dashboard review

1. Connect with the administrator token, verify enabled and cold states, then use **Add service** to register a mock with two unique aliases.
2. Edit the mock, disable it and verify that model discovery no longer lists either alias.
3. Open Services, Queue and Overview at desktop and phone widths. Confirm there is no horizontal page overflow and the dialog remains usable.
4. Export the registry. Check that credentials and launch arguments are absent. Remove only the test service and lock the console.

## Evidence boundaries

The initial macOS development run used Rust 1.101.0, the Python standard-library
fixture, the OpenAI Python client 2.54.0 and Chromium. It exercised synthetic
responses and real loopback transport. Performance under real inference,
Linux accelerator compatibility and device reclaim need separate validation.
Do not extrapolate model speed from a fixture or assume API compatibility beyond
the specific methods, fields and clients tested here.

## Measure the gateway

`python3 tests/measure.py` starts an isolated debug daemon and a test child
that deliberately sleeps 150 ms before listening. It samples idle RSS and,
on Linux, process CPU ticks over three seconds. Then it measures one cold
call and 50 pairs of warm calls with fresh client connections. Each pair
alternates direct-to-fixture and through-gateway requests. All 51 gateway
calls must share a single launch. Set `SERVESHIFTAI_BIN` to an absolute binary
path for a release build or a custom target directory.

The difference of medians is descriptive. Process scheduling, connection
reuse, thermal conditions and background activity can change it. A zero
sample of CPU ticks can reflect timer resolution. The timings include no
token generation, weights, accelerator initialization or device operations.

## Optional console and hardware checks

Run `python3 tests/dashboard.py` after building, with Chrome and Node.js
available and `playwright-core` resolvable by Node. For an isolated install,
use `npm install --prefix .local/browser playwright-core` and set
`NODE_PATH=$PWD/.local/browser/node_modules`. The test starts its own daemon.
It checks system theme following, persistence, route selection, manual routes,
resource editing, lifecycle buttons, mobile layout and locking. Setting
`DOC_SCREENSHOTS=1` substitutes synthetic host metrics and regenerates both
documentation images.

On a Linux workstation with two NVIDIA GPUs and the standard driver utility
at `/usr/bin/nvidia-smi`, run `python3 tests/live_admission.py`. This separate
test reads actual telemetry, pins a synthetic service per device using its
UUID, releases one and checks the other's state. It requires enough measured
free memory. No CUDA allocation or GPU setting change occurs.

A Linux debug run of revision `ba421e7` passed 14 Rust tests, 11 gateway
checks and the two-device admission check. The measured fixture cold call took
264 ms. Across 50 warm pairs the direct median was 0.447 ms and the gateway
median was 1.111 ms. Idle gateway RSS was 13,004 KiB. The three-second CPU
sample was 0.333% of one core and excludes the NVIDIA utility subprocess.
This is a single development run. Repeat before comparing deployments.

## Phase 2 hardware and ownership

The [Basalt example](basalt.md) explains the opt-in hardware checks and records
a physical handoff with a streamed vision request. The default test suite
uses synthetic workloads. Only the Linux test for abrupt daemon termination
requires Linux parent-death signaling. The hardware tests need separate
operator authorization and quiet cards.

For API review test both the positive and negative authorization paths.
Verify that an inference-only client cannot read the administrator route.
Check independent upstream Bearer, Basic and header API keys against the local
fixture. Validate the downloaded descriptions with an OpenAPI 3.0 validator.
Verify that copied cURL contains credential placeholders, and close and reopen
the API dialog to check that credentials are cleared.

## Protocol and render checks

The default fixture verifies endpoint selection before launch, model mapping,
credential isolation, speech audio streaming (`audio/wav`, `audio/pcm`),
detection SSRF rejection (refusing `http://`, `file://` and non-image data URIs
before admission), closed-world ComfyUI graph validation (both built-in Wan MP4
and custom `--workflows` PNG templates), scoped interruption, bounded archive
retention (`--archive-max-jobs`, `--archive-max-mib`, `expired` eviction,
running-job protection and explicit `DELETE`), cold retrieval and restart
persistence. On Linux an isolated test kills its own gateway during a synthetic
render and verifies that the managed child exits and the ticket becomes
interrupted without a second launch. The optional browser check also verifies
that editing resolution and frame count updates the graph, authorization
preserves drafts, speech and detection interfaces appear in the editor and API
explorer, and history fits a narrow screen.

A Linux debug run passed 27 Rust tests, 21 gateway contract tests (including
both Linux parent-death checks), `tests/live_admission.py`,
`tests/worker_recovery.py`, and `tests/measure.py` (264.7 ms cold, 0.465 ms
direct median vs 1.315 ms gateway median, 16,112 KiB idle RSS, 0.333% idle CPU).
The OpenAI Python client 2.54.0 verified `audio.speech.create` WAV retrieval
against the local loopback fixture.

The [video exercise](video.md) describes opt-in hardware checks (`tests/media_suite.py`),
timing, audio, image, detection, video verification and the limits of supported
workflows.
