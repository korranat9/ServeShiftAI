# 0009. Local access and approved installation

Status: accepted. [ADR 0010](0010-account-isolation.md) replaces the access and sign-in model below.

## Decision

Keep the environment administrator token as the recovery owner. Only that
credential can manage people and issue keys. The original inference token
continues to work for existing clients. Give each person independent console
and API credentials. Each credential has a random secret and a separate public
identifier. SQLite stores the SHA-256 digest of the high-entropy secret, the
owner, scope and issuance time. Every authenticated request checks current
account state. Disabling an account suspends its keys. Deleting it revokes them.
Existing requests and open sockets can finish after revocation.

| Role | Read status and service specs | Control services | Edit registry and install | Inference key |
|---|---|---|---|---|
| Client | No | No | No | Yes |
| Viewer | Yes | No | No | No |
| Operator | Yes | Yes | No | Yes |
| Admin | Yes | Yes | Yes | Yes |

The trust boundary remains one team. API access includes all enabled routes
and shared render history, including deletion. Do not use this as tenant
isolation. A role change can reactivate previously issued keys. Revoke old
keys when transferring responsibility. Keep the database private.

## Installation boundary

The operator supplies a trusted package manifest and separately approves
executable profiles. The browser submits only a package ID. The gateway checks
the candidate catalog, serializes installs, verifies each asset by length
and SHA-256 and publishes each file without replacing an existing destination.
Only then can a revision-checked registry update register the service.
Conflicts or a later file failure can leave verified files available for retry.
Closing the browser does not cancel a transfer. Use a private destination
tree owned by the operator. Never accept untrusted manifests, writable parent
directories, privileged targets or embedded credentials. Review remote hosts,
redirects, licenses, space and model provenance before enabling packages.
No launch permission is granted by downloading weights.

## Operator walkthrough

Prepare a CUDA Python environment with the dependencies in the
[media guide](../video.md). Set up live GPU admission in **Settings → Resources**. From the
repository root, generate profiles and a manifest in a new private directory.

```sh
python3 examples/packages.py "$HOME/ssa-library" --python "$VIRTUAL_ENV/bin/python"
```

Optionally pass `--profiles /absolute/path/profiles.json` to merge existing
profiles or `--cache /absolute/path/models` to copy pinned files from
`detector/` and `e5/` offline. The default HTTPS downloader requires
`/usr/bin/curl`. Review the generated files, including ports 18691 and 18692.
Keep the adapter scripts and interpreter in place. Include these options when starting the daemon.

```sh
serveshiftai --profiles "$HOME/ssa-library/profiles.json" \
  --packages "$HOME/ssa-library/packages.json"
```

Choose **Services → Install**, then **Install** beside a package. Open **Services** to
start it or run an API example. Registration uses the existing scheduler.
Service removal retains downloaded files. To add a package, supply a standard
service object and a files array. Each file declares an absolute target, a
local absolute source or HTTPS URL, bytes and lowercase sha256. An empty array
registers a service whose dependencies are already installed.

For account provisioning, see [the updated setup](0010-account-isolation.md).

## Verification

Run `scripts/check.sh` and `python3 tests/dashboard.py` with Chrome and
playwright-core available. For an optional private simulated soak run
`python3 tests/soak.py ./private-run --seconds 86400 --interval 30`.
Each cycle issues a credential, checks a completion, tests scope separation,
revokes the credential and checks that it is rejected. Inspect the final
completion marker and the Linux RSS samples in `samples.jsonl`. This checks
gateway behavior without exercising GPU inference or model downloads.

## Review public Hugging Face weights

The operator can search public model metadata without sending any prompts,
credentials or hardware details. Use a trusted private model directory.

```sh
python3 scripts/model_library.py search multilingual-e5-small
python3 scripts/model_library.py inspect intfloat/multilingual-e5-small
python3 scripts/model_library.py pin intfloat/multilingual-e5-small \
  614241f622f53c4eeff9890bdc4f31cfecc418b3 model.safetensors \
  "$HOME/models/e5/model.safetensors"
```

Review the model card, license, exact revision, checksum and runtime compatibility.
The last command emits one file entry for the package manifest. Add required
tokenizer and configuration assets separately. Only GGUF and safetensors files
with published SHA-256 metadata can be pinned this way. The tool never approves
an executable or starts a model. Add `--fetch` to the pin command for terminal
progress and retry the identical command to resume where supported. One writer
per destination is required. Existing targets are checked and never replaced.

In **Services → Install**, search approved packages by model, name, ID, alias or
protocol. Budget checks use configured limits, including GPU affinity. Live
availability and worker readiness are checked separately at launch.
