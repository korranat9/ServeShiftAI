# Two-card Muse Glimmer example

This opt-in Linux example uses [Basalt v0.12.0](https://github.com/jesdga95/basalt/releases/tag/v0.12.0)
and the engine maintainer's [Muse Glimmer 1.5 30B NVFP4 pack](https://huggingface.co/jesdga/Muse-Glimmer-1.5-Basalt).
Review [model configuration](https://github.com/jesdga95/basalt/blob/v0.12.0/docs/models/museglimmer.md)
and the model and engine licenses before use. Neither is distributed here.
The model file is 19,307,681,408 bytes. It includes a DFlash 2 drafter and
vision tower. Allow additional space for the runtime and cache.

The recipe targets two RTX 5060 Ti 16 GB cards. It uses a 1:1 layer split,
FP16 KV cache, 131,072 configured context, 16 speculative tokens, dynamic
vision and 1,536 MiB of engine reserve. Each card needs its own headroom.
The profile reserves both cards exclusively, 12 GiB per card, six logical CPU
threads and 16 GiB of RAM. These are admission estimates. The 90-second warm
timeout is a starting point for interactive use. Tune to your workloads.

## Prepare an isolated profile

Use an unprivileged Linux x64 account, compatible NVIDIA driver and CUDA 13
cuBLAS, util-linux setpriv, Python 3.12–3.14 and the native Basalt release.
Install the release's Python dependencies into a dedicated virtual environment
using the included lockfile. Keep all state outside the source tree or under
a private ignored directory. Choose unused loopback ports. Do not configure a
second controller for the same engine.

| Artifact tested | SHA-256 |
| --- | --- |
| basalt-v0.12.0-linux-x64.tar.gz | `c8366c300cf896b3bf5221b9a15a52dae27735c1429af51ae7b4712e5f948244` |
| Muse-Glimmer-1.5-30B-NVFP4.basalt | `81e22de281e86879333edc91f5a0b1c9e0bbd98c58f9a6da013921260cab385e` |

From the repository root set BASALT, ENGINE_PYTHON and MUSE_PACK to the
absolute paths to the verified engine binary, virtual environment interpreter
and model file. Use a new output directory. Omit the nvcc line and the worker
argument for inference alone.

```sh
umask 077
mkdir -p .local
cargo build --locked
nvcc -O2 -arch=sm_120 examples/idle_cuda.cu -o .local/idle_cuda
python3 examples/basalt_pair.py --engine "$BASALT" --python "$ENGINE_PYTHON" \
  --pack "$MUSE_PACK" --worker .local/idle_cuda --out .local/muse
```

Review the generated catalog and profiles. Both background workers start
disabled. Each runs a low duty cycle CUDA stencil on one visible device.
The example binds Basalt to loopback port 18581 and uses
`--health-loading 503` so a listening socket alone cannot indicate readiness.
Keep the local network boundary trusted. Direct access to the engine bypasses
gateway authentication.

```sh
export SERVESHIFTAI_ADMIN_TOKEN="$(openssl rand -hex 32)"
export SERVESHIFTAI_API_TOKEN="$(openssl rand -hex 32)"
bin=target/debug/serveshiftai
"$bin" --profiles .local/muse/profiles.json --db .local/muse/registry.sqlite &
gateway_pid=$!
```

After the gateway is listening run `"$bin" apply .local/muse/catalog.json`
once against that empty registry. Reuse the database on subsequent starts.
Open the [console](http://127.0.0.1:8484), select **API**, authorize with
the inference token and try a request. The model alias is `muse-1.5`.
See [idle scheduling](idle.md) to run the background example. To shut down
this instance run `kill -TERM "$gateway_pid"` and `wait "$gateway_pid"`.

## Physical acceptance test

Stop the example daemon first. Run this only on two approved, quiet GPUs with
the supplied compiled grid worker and reviewed example files. The script runs
a temporary gateway, allocates real memory and performs real model inference.
It changes timeouts and enables the workers in its own temporary registry.
It also starts a separate copy of the grid worker on the first device to
verify that the gateway leaves another owner's process untouched.

```sh
python3 tests/live_admission.py
python3 tests/worker_recovery.py
python3 tests/handoff.py .local/muse
```

The recovery checks run real CPU-only test children against GPU reservations,
including one that ignores graceful stop. The handoff script measures driver
memory before, during and after inference. It checks arithmetic, a streamed
answer about a synthetic red image, reuse of the resident model, restart of
both workers and an independent pause. It requires Python 3.10+.

## Example measurements

One Linux debug run used two 16 GB RTX 5060 Ti devices. The baseline excluded
existing desktop allocations. An earlier direct comparison with INT8 KV and
the default split allocated 13,201 and 6,103 MiB. Equal shares with FP16 KV
allocated 9,855 and 9,483 MiB in a separate direct run. We selected the
latter for more balanced headroom. These runs measure different combinations
of options. They do not isolate the effect of the KV type on speed or quality.

| Through the gateway, equal shares | Observation |
| --- | --- |
| Grid workers before the request | 901 MiB each above the baseline |
| Both workers released, model starting | 1.11 s after submission |
| Measured resident increase | 9,483 and 9,777 MiB |
| First response, including handoff and loading | 16.79 s |
| Repeated short arithmetic request | 0.37 s |
| Released after the last request | 4.41 s including a 3 s warm timeout |
| Both workers back | 8.58 s after the last request, including a 2.5 s grace period |

The direct server reported 94.9 generated tokens/s for one 208-token sample,
including reasoning tokens. This is a single engine measurement. The repeated
prompt benefits from caching. Neither the full context length nor sustained
throughput was tested. Memory readings vary with workload and driver activity.
