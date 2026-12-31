# 0008. Keep render admission and archive outcomes consistent

Status: accepted

## Context

Two services sharing a ComfyUI port could admit work independently to the
same queue. A custom workflow could also share the built-in display name.
When a single output exceeded the entire archive budget, pruning could evict
other services' media before expiring that output. Clients could receive a
success event for a file they could never download.

## Decision

Reserve each ComfyUI port for one service definition. Use the service ID
and the configured workflow map to select the editor. Display names remain
labels. Send editable input constraints and links to the dashboard through
the authenticated workflow route. The gateway still validates the full graph
before admission. Each workflow continues to return one output.

Do not write a blob larger than the global byte budget. Keep its terminal
row as expired and apply the normal per-service row cap. Emit the committed
state on the WebSocket. On a failed write, attempt a metadata-only update
and report a storage error. If SQLite remains unavailable, the row may
still be marked running until the next recovery.

Enable incremental vacuum before the first table in a new database.
Leave existing databases in their current mode.

## Consequences

Operators with multiple ComfyUI definitions on the same port must assign
dedicated ports before upgrading. Two engines can share one GPU over time
using exclusive placement and distinct work directories. The archive limit
covers retained media bytes. Database page overhead, engine output folders
and engine caches remain separate.
