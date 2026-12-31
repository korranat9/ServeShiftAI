# Performance baselines

ServeShiftAI separates **gateway overhead** (authentication, admission locking,
header filtering and loopback proxying) from **engine cold start and model
inference time**. Never compare a synthetic loopback fixture against real token
generation or diffusion latency.

## Reproducible release packages

Built via `./scripts/package.sh` with `--release --locked`, `lto = "thin"`,
`codegen-units = 1`, `strip = "symbols"`, `ZERO_AR_DATE=1`, remapped source and
target paths, sorted USTAR members and pinned `SOURCE_DATE_EPOCH`.

| Platform | Target | Binary size | Archive size | Reproducible across two clean target directories |
| --- | --- | ---: | ---: | --- |
| Linux (Ubuntu, kernel 7.0, `rustc 1.93.1`) | `x86_64-unknown-linux-gnu` | 6.9 MiB | 3.2 MiB | Verified (identical SHA-256) |
| macOS (Apple Silicon, `rustc 1.101.0`) | `aarch64-apple-darwin` | 5.8 MiB | 2.8 MiB | Verified (identical SHA-256) |

## Gateway overhead (synthetic loopback fixture)

Measured with `python3 tests/measure.py` against the extracted release binary
(50 alternating direct-to-fixture and through-gateway warm pairs over fresh
loopback connections; the fixture sleeps 150 ms before listening on cold start):

| Platform | Cold call | Idle RSS | Idle CPU (3 s) | Direct median (p95) | Gateway median (p95) | Gateway overhead (median delta) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Linux x86_64 (24-thread host) | 262.6 ms | 9,556 KiB | 0.0% | 0.443 ms (0.490 ms) | 0.651 ms (0.717 ms) | **+0.208 ms** |
| macOS arm64 | 322.7 ms | 8,864 KiB | n/a | 0.296 ms (0.548 ms) | 0.454 ms (0.763 ms) | **+0.157 ms** |

## Gateway overhead vs. real engine inference latency

Measured on Linux x86_64 with two NVIDIA RTX 5060 Ti 16 GB GPUs using the
extracted release binary and `python3 tests/benchmark_engines.py` (alternating
warm direct-to-engine and through-gateway requests after warm-up):

| Engine & protocol | Placement | Cold start (incl. engine load) | Direct engine median (p95) | Through gateway median (p95) | Gateway delta (median) |
| --- | --- | ---: | ---: | ---: | ---: |
| Multilingual E5 Small (`/v1/embeddings`, 2 texts, 20 pairs) | GPU 0 (CUDA) | 6,629.3 ms | 7.266 ms (15.779 ms) | 7.891 ms (13.696 ms) | **+0.625 ms** |
| RT-DETR r18vd (`/v1/detections`, 256 × 256 PNG, 20 pairs) | GPU 1 (CUDA) | 5,327.9 ms | 21.103 ms (25.904 ms) | 21.533 ms (24.060 ms) | **+0.430 ms** |
| MakHamTTS (`/v1/audio/speech`, Thai WAV, 10 pairs) | CPU only (2 threads) | 4,297.5 ms | 603.394 ms (658.614 ms) | 608.230 ms (648.935 ms) | **+4.836 ms** (<0.8%) |

Additional multi-GPU cold handoff measurements (including engine unload, fresh
NVIDIA telemetry confirmation and model reload) are documented separately in
[basalt.md](basalt.md) (Muse Glimmer 1.5 30B NVFP4: 94.9 tok/s engine sample,
16.79 s cold handoff, 0.37 s warm short reply) and [video.md](video.md) (Wan
2.2 TI2V 5B video and PNG keyframe renders).

## Measurement limits

- Each table reports a single workstation run with fresh loopback connections
  per request; persistent HTTP keep-alive pools, concurrent batching, longer
  contexts and thermal throttling will shift absolute numbers.
- Idle CPU ticks on Linux reflect `/proc/<pid>/stat` resolution over three
  seconds and exclude the separate `/usr/bin/nvidia-smi` polling subprocess.
- Cold start times are dominated by Python, CUDA, model loading and engine
  readiness rather than gateway scheduling.

## Concurrent account sessions

The opt-in mixed workload uses a private test daemon, a temporary registry
and the [media adapters](video.md). Run it only on an available host with
two compatible CUDA GPUs and the three model directories already prepared.

```sh
cargo build --locked
python3 tests/benchmark_engines.py --media /absolute/path/to/media --mixed-seconds 120
```

This mode creates separate accounts for E5 on GPU 0, RT-DETR on GPU 1
and MakHamTTS on CPU. Each account can call one service. The test checks
denied cross-service requests before starting and rejected sessions after
sign-out. One cold request per engine runs concurrently. The timed phase
submits one concurrent batch per cycle with up to one second of rest
between batches. It checks the vector length, detection response structure
and WAV header. Median and p95 include the gateway and model. The results
measure latency under low-rate mixed traffic.

A Linux debug build at `cf6a0cb` with two RTX 5060 Ti cards completed 74
warm batches in 120 seconds. All 222 timed requests passed output checks.
Each session was denied on a different service and after sign-out.

| Workload | Cold (ms) | Warm median (ms) | Warm p95 (ms) |
| --- | ---: | ---: | ---: |
| E5, GPU 0 | 4827.67 | 9.353 | 10.800 |
| RT-DETR, GPU 1 | 5007.65 | 25.367 | 28.782 |
| MakHamTTS, CPU | 4506.66 | 630.973 | 661.394 |

## Gateway soak

Run `python3 tests/soak.py results --seconds 86400 --interval 30` in a
fresh output directory. Each cycle issues a key, calls the demo service,
checks administrative isolation, revokes the key and verifies idle state.
Review progress with `python3 scripts/soak_report.py results/samples.jsonl`.
Add `--require-seconds 86400` to require a completion record for a full day.
A partial stream can also indicate an aborted run. Inspect the process exit
status and logs before reporting success.

The report compares the first and last tenth of available Linux RSS samples.
Inspect the peak and largest sample gap as well. A change in resident memory
alone cannot establish a leak. Platforms without procfs omit RSS statistics.
