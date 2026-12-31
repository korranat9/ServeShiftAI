# 0013 · GPU history, request limits and operator alerts

## GPU history

Owners and admins open **Overview → GPU history**. The gateway samples its
existing host telemetry every 30 seconds, including when no dashboard is open.
SQLite retains seven days. Samples are keyed by device UUID and time bucket.
The first observation arrives after startup. Missing readings stay missing.

Choose one hour, 24 hours or seven days. Buckets span 30 seconds, five minutes
or 30 minutes respectively. Temperature uses the highest reading in a bucket.
Utilization, VRAM percentage and watts use averages. Hover over a chart for
local times and values. The graph refreshes while open.

## Request limits

The installation owner opens **Settings → Manage limits**, chooses an account
and enters a daily request quota or a rolling 60-second limit. Zero disables
each restriction. Both default to zero. Daily counters roll over at midnight
UTC. Changing an active policy retains its counters. Disabling both clears
the counters. Counting starts when a policy is enabled.

The gateway checks named accounts after request validation and authorization
and before acquiring a service lease. API keys and dashboard sessions share a
counter across all services. The check and reservation share one transaction.
A rejected reservation does not spend the other allowance. An accepted
submission consumes one unit even if scheduling, startup or inference fails.
Queue retries from a client count as new submissions. Discovery, management,
ComfyUI status and media reads do not count. Usage reports measure admitted
work separately. Legacy shared tokens have no account identity and are exempt.
Disable them on installations enforcing account quotas.

## Alerts

Under **Settings → Manage alerts**, owners and admins can opt into GPU
temperature and VRAM thresholds, service errors and limit denials. Zero
disables a threshold. Service errors and GPU conditions are sampled every
30 seconds, so very short events may be missed. Limit denials are recorded
at request time. Identical messages repeat at most once per 15 minutes.
The shared inbox keeps the latest 200 events, including previously read
events. Marking a batch read affects all administrators.

Browser notifications are optional per account and browser. They require
site permission and an open, signed-in dashboard. The gateway retains events
while the browser is closed. No notification payload goes to a third party.

## Verification

Run `scripts/check.sh` and `python3 tests/dashboard.py`. The registry suite
checks retention, restart, alert grouping and window expiry. The gateway suite
checks concurrent limits, role isolation, shared credentials and rejection
before cold start. Browser tests exercise the forms and chart with synthetic
samples. On a live host verify readings in an isolated registry with the
operator's permission before changing production policies.
