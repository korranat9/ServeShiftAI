# Dependencies and license review

ServeShiftAI is licensed under [Apache-2.0](../LICENSE). No model weights,
inference engines, CUDA libraries or third-party binaries are bundled in this
repository.

## Automated verification

Run the workspace audit from the repository root:

```sh
python3 scripts/audit_deps.py
```

The audit verifies:

1. `unsafe_code = "forbid"` is active in the root `Cargo.toml` and inherited by
   `serveshiftai-registry`, `serveshiftai-runtime` and `serveshiftai`.
2. Every external crate resolved in `Cargo.lock` declares an SPDX license
   expression satisfiable exclusively with permissive licenses (`Apache-2.0`,
   `Apache-2.0 WITH LLVM-exception`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause`,
   `ISC`, `Unicode-3.0`, `Zlib`, `BSL-1.0`, `Unlicense`, `CC0-1.0`).

## Direct workspace dependencies

| Crate | Workspace member(s) | Purpose | License |
| --- | --- | --- | --- |
| `anyhow` | registry, runtime, daemon | Error propagation | MIT OR Apache-2.0 |
| `argon2` | daemon | Password hashing | MIT OR Apache-2.0 |
| `passkey-auth` | daemon | WebAuthn ceremonies | MIT OR Apache-2.0 |
| `totp-rs` | daemon | Authenticator codes | MIT |
| `qrcode` | daemon | Local enrollment QR codes | MIT OR Apache-2.0 |
| `sha2` | daemon | Token digests and model verification | MIT OR Apache-2.0 |
| `base64` | daemon | Media transport | MIT OR Apache-2.0 |
| `async-stream` | daemon | Streaming HTTP/SSE bodies | MIT |
| `axum` | daemon | Loopback HTTP & WebSocket server | MIT |
| `clap` | daemon | CLI parser | MIT OR Apache-2.0 |
| `futures-util` | daemon | Async stream utilities | MIT OR Apache-2.0 |
| `nix` | runtime | Unix signal delivery | MIT |
| `reqwest` | runtime, daemon | Local loopback HTTP client | MIT OR Apache-2.0 |
| `rusqlite` | registry | Embedded SQLite registry & render archive | MIT (bundles Public Domain SQLite) |
| `serde` / `serde_json` | registry, runtime, daemon | JSON serialization | MIT OR Apache-2.0 |
| `serde_yaml_ng` | registry | OpenAPI/Swagger YAML import | MIT OR Apache-2.0 |
| `subtle` | daemon | Constant-time bearer token checks | BSD-3-Clause |
| `sysinfo` | runtime | Host CPU and RAM telemetry | MIT |
| `tokio` | runtime, daemon | Async runtime and process control | MIT |
| `tokio-tungstenite` | daemon | ComfyUI progress WebSocket client | MIT |
| `uuid` | daemon | Gateway-generated render IDs | Apache-2.0 OR MIT |
| `tempfile` | daemon, registry, runtime | Isolated test directories | MIT OR Apache-2.0 |

## Resolved transitive inventory

As audited against `Cargo.lock` (256 external crates across Unix, Linux, macOS
and Windows target metadata):

- **0** missing or unknown licenses
- **0** copyleft-only crates (the two `r-efi` metadata entries offer
  `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, satisfied under Apache-2.0/MIT)
- Non-MIT/Apache permissive clauses present in transitive dependencies:
  - `BSD-3-Clause`: `subtle` (`MIT AND BSD-3-Clause`: `matchit`)
  - `Unicode-3.0`: `icu_*`, `litemap`, `potential_utf`, `tinystr`, `writeable`,
    `yoke`, `zerofrom`, `zerotrie`, `zerovec`, `unicode-ident`
  - `Zlib`: `foldhash`
- Bundled C library: `libsqlite3-sys` compiles SQLite (Public Domain) statically
  into the binary so no system SQLite shared library is required at runtime.

## Optional example engines (not bundled)

Operators who choose to install optional examples download third-party engines
and model weights independently under their own licenses:

- **Basalt** & **Muse Glimmer 1.5**: see [basalt.md](basalt.md)
- **ComfyUI** & **Wan 2.2 TI2V 5B**: see [video.md](video.md)
- **MakHamTTS** (`pythainlp/MakHamTTS`), **multilingual-e5-small**
  (`intfloat/multilingual-e5-small`), **RT-DETR r18vd** (`PekingU/rtdetr_r18vd`,
  Apache-2.0): pinned by commit SHA and SHA-256 in
  [examples/video/models.json](../examples/video/models.json).
