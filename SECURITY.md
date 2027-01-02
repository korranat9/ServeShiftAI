# Security policy

Only the development branch main receives fixes. This preview has no production support commitment. Report vulnerabilities through [private vulnerability reporting](https://github.com/korranat9/ServeShiftAI/security/advisories/new). Include affected revision, a minimal synthetic reproduction and impact. Do not publish tokens, prompts, logs with personal data or exploit details in an issue.

Use a dedicated unprivileged user, private state directory and loopback networking. Keep the administrative surface off public networks. Protect local launch profiles as executable code. Use separate high-entropy client and administrator credentials. Do not store tokens in model names, arguments or URLs. Treat all registered engines as trusted recipients of requests.

Mock resource slots cannot protect a real device from contention. A loopback socket alone does not identify its owner. Never put untrusted users or engines in the same trust boundary as local administrative access.

Review every imported operation as a capability granted to all inference
clients. A path can mutate data even on a loopback service. Do not register
administrative endpoints or secrets in examples. Examples are stored in the
registry and included in exports. The importer ignores server URLs and resolves
only local schema pointers. Treat exported hardware identifiers as private.

Live measurements are advisory. They cannot prevent external allocations,
enforce CPU quotas or constrain an uncooperative process. A managed program
can execute in simulation mode. Use the mock controller for synthetic work.

Auto-start is restricted to registered idle definitions. Approve only trusted
foreground executables and directories. Linux process launches require
`/usr/bin/setpriv`. A child inherits the registry lock through standard input
and can prevent restart while it remains alive. Review [ownership and recovery](docs/adr/0004-idle-workers.md).

The [API explorer](docs/explorer.md) keeps credentials in memory. An approved
custom route may send a separately provided upstream credential. A malicious
or misconfigured upstream can echo data. Protect local services, avoid secrets
in request examples and do not share responses without review.

Use a dedicated ComfyUI profile with only reviewed custom nodes and review any
`--workflows` file as trusted configuration. The inference token grants access
to the render history of enabled ComfyUI services, including downloads,
interruption and deletion. A reused service ID exposes its previous history.
Keep the SQLite file private. Configure `--archive-max-jobs` and
`--archive-max-mib` to bound retained media on disk. Engines may keep their own
copies of prompts, logs and media. Protect those directories and backups as
well. Detection endpoints reject remote URLs and local file paths, requiring
inline base64 image data URIs within the 8 MiB request cap.

Use [individual accounts](docs/adr/0010-account-isolation.md) and restrict
service grants before sharing access. The environment owner credential is a
recovery mechanism outside account 2FA. Restrict access to it, the legacy
inference token and database backups containing authenticator secrets.
Archive isolation applies only at the gateway. Keep engine ports and output
directories inaccessible to API users.

Complete [first-run setup](docs/adr/0011-first-run.md) before sharing the
gateway. Any local process with access to an unclaimed installation can claim
it. On shared hosts supply the optional administrator credential on first
launch to disable unauthenticated setup. Treat console sessions as secrets
with both management and inference capabilities within their grants.


## Optional owner commands

Enabling `--allow-idle-commands` grants anyone holding an owner session the
ability to run arbitrary programs with the gateway account's permissions.
Use only on a trusted private installation. Keep the SQLite registry and
backups private and restore only trusted snapshots. Leave this option off
when owners must be restricted to operator-reviewed launch profiles.
