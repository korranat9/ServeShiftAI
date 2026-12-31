# Product brief

ServeShiftAI is an always-available front door to local AI services. Its first users are people running multiple engines on a machine with limited GPU memory. A single installation should be useful on a laptop in mock mode and on a Linux workstation running trusted local services.

## An operator's view

Choose and configure your model and inference engine. You can use an existing HTTP endpoint or prepare a launch profile. Downloading weights alone does not register a service.

Register a service once. Give it a display name, model aliases, readiness check, capacity requirement, concurrency and queue limits, warm retention period and startup and shutdown deadlines. A client can discover an enabled model while the service is cold. The dashboard distinguishes discovery, residence and readiness. If another service owns the necessary resources, the client waits within a bound or receives an explicit error.

A service can be observed through HTTP or started using a trusted operator profile. Ordinary inference clients cannot provide commands, environment variables, ports or upstream URLs. The product never assumes that an arbitrary operating system process can move to another GPU.

## A request's view

A long conversation may include tools, images or structured output. The gateway should preserve the supported upstream contract. During a cold start, it must avoid invented model output. A client disconnect should abandon queued work and release active request accounting. A backend error must not cause a second submission of the same work.

## Resource admission

Opt-in live admission combines stable device identities, per-device memory and measured headroom with host CPU and RAM limits. Two 16 GiB cards cannot satisfy a 32 GiB single-device requirement. A two-device job must acquire both devices together. Running requests and external clients are protected.

## Beyond the first release

An explicitly enabled [idle worker](idle.md) can use spare capacity. It declares whether it may yield. The scheduler checks release and applies a grace period before resuming. Wallets, mining logic, profitability decisions and marketplace commitments stay outside the product.

Native routes include Embeddings, stateless Responses, standalone Speech, inline-image Detection and operator-reviewed ComfyUI image or video workflows. A render retains its reservation through archival, and SQLite archive usage is bounded by job count and byte caps. Audio transcription, arbitrary client-authored graphs and reranking adapters remain future work.
