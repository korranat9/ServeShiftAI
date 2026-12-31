# Validation guide

## Local checks

From the repository root run the following on a Unix development machine.
The Python contract tests require only the standard library. They bind ephemeral
loopback ports, create private temporary registries and clean up their own
foreground children. They never use an existing model, a cloud account or a GPU.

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
