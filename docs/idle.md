# Running work on idle GPUs

Idle work is opt-in. Start with **Add worker** and **Mock**. Give it a name
and ID, choose one logical GPU, set an idle delay and select **Interruptible**
for a task that can be restarted from the beginning. Save it paused.
Choose **Resume** to enable automatic starts. Choose **Pause** to disable them
and stop that worker. A paused worker stays paused after restart.

A real task needs a trusted local process profile with port zero. It must
remain in the foreground, keep standard input open, obey CUDA_VISIBLE_DEVICES,
own the CUDA contexts directly and handle SIGTERM. The [Pearl supervisor](../examples/pearl/README.md) is a Linux-specific exception for Docker-managed CUDA processes. Use the console to set
**Resources → Use detected hardware**, set conservative ceilings and save
while no reservations exist. Under **Idle workloads** choose the profile,
reserve entire devices and set realistic CPU, RAM and per-card memory.
Never assign a workload that cannot tolerate administrator shutdown.

| Setting | Behavior |
| --- | --- |
| Idle delay | Wait continuously for the same eligible placement. A changed device or pending request resets the timer. |
| Retry after exit | Zero requires manual resume. Positive values add a cooldown of at least one second before another grace period. |
| Interruptible | Automatic pressure can ask this worker to yield with SIGTERM. A protected worker holds its lease and demand waits or expires. |
| Whole host | Require no other reservations, at most 25% CPU usage and all observed GPUs quiet. While running, the worker reserves admission across the host. |
| Stop timeout | Automatic yield retains the reservation on timeout. Investigate before choosing Pause, which can force-stop that owned child. |

Live workers require a GPU load reading at or below 10% and at most 256 MiB
of reported compute allocations on each selected device. This small allowance
accommodates desktop clients. Missing measurements prevent launch. Existing
graphics allocations still reduce available VRAM. An interruptible worker
also yields when other compute allocations on its card exceed the allowance,
free VRAM drops below 512 MiB or required memory telemetry disappears. A small
or short-lived application can fall below these thresholds. Use explicit
device exclusions where sharing is unacceptable.

## Watch a handoff

1. Resume one interruptible worker per device. Watch its countdown and the assignment on the GPU card.
2. Choose **Chat** for an enabled two-GPU model and enter the separate inference token. The request waits while the workers exit and the scheduler checks a later hardware sample.
3. When the model replies, let its idle timeout expire. Observe both workers restart after their configured delay.
4. **Start** pins a model. It can also request a handoff from interruptible workers. **Auto** returns it to on-demand operation. **Drain** releases an idle instance while keeping it enabled.

From an administrator shell, try the same controls with the example IDs.

```sh
bin=target/debug/serveshiftai
"$bin" resume grid-0
"$bin" resume grid-1
"$bin" watch --count 20
"$bin" start muse
"$bin" status
"$bin" auto muse
"$bin" pause grid-0
"$bin" pause grid-1
```

See the [two-card example](basalt.md) and [ownership decision](adr/0004-idle-workers.md).
