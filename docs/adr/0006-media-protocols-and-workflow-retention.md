# 0006. Native speech, detection, approved workflows and bounded retention

Status: accepted

## Context

Phase 3 initially exposed Thai narration only inside a single hardcoded ComfyUI
video graph and left object detection to custom OpenAPI routes. Hardcoding one
graph in the binary blocked additional image or video workflows, while keeping
completed media blobs in SQLite without limits allowed unbounded disk growth.

## Decision

Add `speech` (`POST /v1/audio/speech`) and `detection` (`POST /v1/detections`)
to the versioned catalog protocol set. Both require live loopback engines,
unique aliases and upstream model rewriting, and both retain the existing
synchronous lease lifetime through response completion or cancellation.

- Speech requests validate non-empty text, voice, optional format and speed
  before admission. The response forwarder permits an explicit allowlist of
  safe audio media types (`audio/wav`, `audio/mpeg`, `audio/ogg`, `audio/opus`,
  `audio/aac`, `audio/flac`, `audio/pcm`) alongside JSON and SSE.
- Detection requests accept only inline base64 image data URIs (`image/png`,
  `image/jpeg`, `image/webp`) within the 8 MiB request limit, rejecting remote
  URLs and local paths before admission to prevent SSRF.
- ComfyUI services load optional operator-reviewed workflow specifications from
  a trusted local `--workflows` JSON file keyed by service ID, falling back to
  the built-in Wan 2.2 template when omitted. Each specification declares an
  exact graph, output node, subfolder, format (`mp4`, `png`, `webp`, `jpeg`),
  byte cap, editable input bounds and cross-field links. Any unapproved node,
  `class_type`, model path or `filename_prefix` change is rejected before
  admission, and archived outputs must pass filename and magic-byte checks.
- The SQLite render archive enforces `--archive-max-jobs` (default 50 terminal
  jobs per service) and `--archive-max-mib` (default 512 MiB total media) on
  startup and atomically on job completion without touching running renders.
  Over-quota media blobs are cleared and marked `expired`; excess terminal rows
  are removed oldest-first. `DELETE /comfy/{service}/history/{id}` deletes a
  non-running entry and returns `409` while running.

## Consequences

Operators can publish additional ComfyUI image and video graphs without
recompiling while keeping closed-world graph validation and single-job leases.
Arbitrary client-authored graphs, multi-file batch outputs, multipart file
uploads and speech transcription remain outside this boundary.

Existing SQLite files migrate in place with a default `video/mp4` media type.
Incremental page reclamation applies automatically to newly initialized
databases; existing databases reuse freed pages internally until compacted
offline. Clients polling late under tight retention caps may observe `expired`
records whose media is no longer downloadable.
