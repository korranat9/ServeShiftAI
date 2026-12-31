# Security policy

Only the development branch main receives fixes. This preview has no production support commitment. Report vulnerabilities through [private vulnerability reporting](https://github.com/korranat9/ServeShiftAI/security/advisories/new). Include affected revision, a minimal synthetic reproduction and impact. Do not publish tokens, prompts, logs with personal data or exploit details in an issue.

Use a dedicated unprivileged user, private state directory and loopback networking. Keep the administrative surface off public networks. Protect local launch profiles as executable code. Use separate high-entropy client and administrator credentials. Do not store tokens in model names, arguments or URLs. Treat all registered engines as trusted recipients of requests.

Mock resource slots cannot protect a real device from contention. A loopback socket alone does not identify its owner. Never put untrusted users or engines in the same trust boundary as local administrative access.
