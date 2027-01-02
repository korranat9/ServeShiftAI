# Running work on idle GPUs

## Dashboard commands

1. Keep the gateway on loopback, secure the owner account and use a dedicated
   unprivileged OS account. Start the gateway with `--allow-idle-commands` in
   addition to its usual arguments. This grants signed-in owners permission to
   run code as the gateway account. Omit the flag to disable both editing and
   automatic starts of Dashboard commands. Existing file profiles still work.
2. In **Settings → Resources** choose **Use detected hardware** and save a live
   budget with room for desktop applications. Changes require an idle registry.
3. In **Settings → Idle workloads → Commands** enter a unique ID, an absolute
   executable path and one argument per line. For example, use
   `/usr/bin/python3` with the following arguments for your own foreground job.

   ```text
   /opt/jobs/render.py
   --input
   /srv/projects/Scene 1
   ```

   Spaces inside a line are literal. Shell syntax is not expanded. A working
   directory also sets HOME. Keep passwords and keys out of arguments, which
   can appear in process listings, the registry and backups.
4. Choose **Save and configure worker**. Select the required GPU count and the
   eligible cards, reserve memory, and set the idle delay, cutoff and cooldown.
   Select one card for a fixed assignment, several for a pool, or leave the
   selection empty for any compatible card. Set count to two for a coordinated
   two-card job. Use separate workers for independent stop and restart.
5. Save paused, then choose **Enable**. Administrators and operators can use
   the usual lifecycle controls for authorized services. Pause and wait for
   release before editing. Remove the service before deleting its command.

A thermal policy stops the entire worker when any assigned GPU reaches the
cutoff or its temperature reading becomes unavailable. The scheduler attempts
SIGTERM then forces termination of the managed child after its stop timeout.
The affected GPU stays unavailable to idle workloads until its cooldown ends.
Deadlines survive gateway restarts. A new launch needs a fresh reading below
the cutoff and another idle delay. AI placement is independent of this policy.
Temperature sampling is periodic. Use hardware protections and choose an
appropriate limit for each device. This feature does not adjust clocks or fans.

The program must honor CUDA_VISIBLE_DEVICES, stay in the foreground, and
clean up its own children when stopped. Process launch does not sandbox code,
enforce GPU isolation or manage program-specific settings. Configure your
applications, credentials and external connections separately.

## File profiles and simulation

Idle work is opt-in. Start with **Add worker** and **Mock**. Give it a name
and ID, choose one logical GPU, set an idle delay and select **Interruptible**
for a task that can be restarted from the beginning. Save it paused.
Choose **Resume** to enable automatic starts. Choose **Pause** to disable them
and stop that worker. A paused worker stays paused after restart.

A real task needs a trusted local process profile with port zero. It must
remain in the foreground, keep standard input open, obey CUDA_VISIBLE_DEVICES,
own the CUDA contexts directly and handle SIGTERM. See [supervised containers](adr/0016-dashboard-workers.md) for the Linux exception. Use the console to set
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
