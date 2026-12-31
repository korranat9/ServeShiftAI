# Operating ServeShiftAI

Start with the [local demo](quickstart.md). The browser and CLI both call the
same loopback admin API. Use an account for the dashboard. The CLI requires the optional administrator token on both daemon and client. External inference clients use personal API keys.

See the [API explorer](explorer.md) for authenticated requests and the
[idle guide](idle.md) for background work.

## Everyday controls

Select **System**, **Light** or **Dark** before or after login. Only the theme
preference persists in browser storage. **Lock console** clears the session.
The dashboard polls once a second. A disconnected view shows the last sample.

| Dashboard | CLI command | Effect |
| --- | --- | --- |
| Overview | `status` | Read the complete state as JSON. Includes the registry and approved profile IDs and ports. |
| Host monitor | `watch` | Follow host load, per-device memory, active services and waiting count. Ctrl-C exits the client. |
| Start | `start demo` | Enable and start immediately if capacity allows. Keep resident until release or daemon exit. |
| Test | `probe demo` | Check the readiness URL without launching anything. Mock results are labeled synthetic. |
| Auto | `auto demo` | Enable on-demand startup and idle release. Drop any pin. |
| Stop | `stop demo` | Disable incoming requests, reject waiters, let active requests finish and release. |
| Drain | `drain demo` | Release a ready service with no active requests or waiters. Leave it enabled. |
| Export registry | `export` | Print an importable catalog in the CLI or download JSON in the browser. |
| Edit, Resources | `apply catalog.json` | Save the complete catalog with optimistic revision checking. |
| Preview routes | `openapi examples/detection.yaml` | Compile candidate operations without publishing them. |

Run the following from the shell where the administrator token is set.
Put a nondefault `--port` before the subcommand.

```sh
bin=target/debug/serveshiftai
"$bin" start demo
"$bin" watch --count 3
"$bin" probe demo
"$bin" auto demo
"$bin" export > .local/catalog.json
```

After a deliberate edit, run `"$bin" apply .local/catalog.json`. Re-export and
merge when a revision conflict occurs. Enabled state persists in SQLite. A
manual pin lasts for this daemon session. An accepted command can still fail
during startup. Inspect status before sending work. A failed **Test** on a cold
managed service is normal. **Start** it, then test again.

External HTTP services stay under their owner's control. Start checks readiness
and reserves capacity. Stop closes gateway access and leaves the server running.
For **Managed child**, a local operator must approve an executable, arguments
and port using [launch profiles](quickstart.md#let-the-gateway-start-a-test-child).
Selecting a profile fills the ID and port. No web or CLI admin operation
can install executables or change their arguments.

## Custom APIs

1. Choose **Add service**, name it `Detector`, use ID `vision` and select **Custom API**.
2. Upload [detection.yaml](../examples/detection.yaml), or paste JSON or YAML and choose **Preview routes**. Without a spec, expand **Add a route without a specification** and enter a method, path, numeric success status and example JSON.
3. Review each method and path. Expand a sample response. Uncheck operations that clients should never call. Start with **Mock** and save.
4. Call the new endpoint using your inference credential.

```sh
curl -fsS http://127.0.0.1:8484/services/vision/detect \
  -H "Authorization: Bearer $SERVESHIFTAI_API_TOKEN" \
  -H 'Content-Type: application/json' -d '{}'
```

The example returns a synthetic bicycle detection. To connect a real API, drain
the mock, edit the controller, select a trusted local HTTP port or approved
profile and set its readiness path. Check the selected methods again before
saving. **Test** probes readiness only. Forwarding a real POST or DELETE can
modify real data. Review the [route contract](api.md#custom-operations).

## Share capacity

**Resources** edits the global budget. Drain reservations and empty the queue
before changing it. The default simulation has 12 logical CPU threads, 48 GiB
of RAM and two logical GPUs with 14 GiB each. The additional `--slots` safety
limit defaults to two. Raise it at daemon startup if more services should
coexist. A bigger slot limit leaves memory checks in effect.

- Set estimates under **Service requirements**. Zero CPU or RAM requests reserve none of that resource. Set GPU count to zero for a CPU-only service.
- A request for two devices at 8192 MiB each needs two distinct eligible GPUs. Picking only one eligible GPU makes that configuration invalid.
- Leave device selection empty for best fit. Select IDs to restrict placement. Choose **Reserve entire devices** to prevent sharing with other scheduled services.
- For example, two services requesting 4096 MiB each can share one 14336 MiB GPU. A third service needing 12288 MiB can use the other one if slots, CPU and RAM allow.
- Requests wait for capacity until the queue deadline. Manual starts can wait for eligible interruptible workers to yield. Other conflicts require available capacity. Inspect queue reasons, pins and active requests before changing limits.

**Use detected hardware** fills the budget and selects live admission.
Review the figures, remove devices intended for unrelated tasks and lower the
CPU and memory ceilings before saving. Clear old device selections on services
before replacing simulated IDs with physical UUIDs. The host monitor always
shows measurements when available, even in simulation. Simulation changes
admission only. A managed executable still runs if configured.

In live mode a managed child receives its assigned NVIDIA UUIDs in
`CUDA_VISIBLE_DEVICES`, or an empty value for zero GPUs. No such filter is set
in simulation. Existing HTTP services cannot be moved. The scheduler trusts
estimates and backend behavior. It provides no OS quota, GPU isolation or
protection against a competing allocation after sampling. See
[the placement decision](adr/0003-placement.md) for assumptions.


## Reading GPU memory

**Free** comes from the most recent device measurement. The allocation bar
shows configured reservations. **Schedulable** is the capacity remaining
under live admission rules. An exclusive service can occupy a device even
when much of its physical memory is still free. Simulation uses the configured
budget. Presets retain their requested resource amounts when the budget is
too small. Review the values and available devices before saving.
