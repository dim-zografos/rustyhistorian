# Security and support

This is an unsigned release candidate. No production version or guaranteed support window exists. Before a stable release, publish supported branches, platform and patch windows, a monitored disclosure route and a security owner. Plan fixes on the current stable line first. Do not rely on preview backports.

## Report privately

Do not open a public issue or attach industrial data, credentials, full configurations, backup images or unredacted logs. Use [GitHub private vulnerability reporting](https://github.com/dim-zografos/rustyhistorian/security/advisories/new) when available, or email Dimitrios Zografos at [zografdimitrios@gmail.com](mailto:zografdimitrios@gmail.com). Include “RustyHistorian security” in the subject. No response deadline is guaranteed.

Provide the affected version, platform, impact and minimum synthetic reproduction. Maintainers should acknowledge privately, assess affected releases, isolate data exposure, coordinate fixes and regression tests, verify affected artifacts and agree on disclosure timing. Treat a leaked key as compromised. Replace affected credentials, remove old permissions, review access, invalidate affected releases and obtain explicit authority before any history remediation.

## Threat boundaries

- Treat collector input, imported history, network clients, JSON, clocks and supplied metadata as untrusted. Authenticate the listener and client with TLS 1.3. Restrict exact leaf fingerprints to one role. A collector or editor is trusted for all tags under its source. Readers are scoped to a list. A compromised editor can change LATEST within its scope. Inspect actor and reason against independent records.
- Protect administrators, the service host, local command line, trust store, state and backups as privileged assets. Access to the host command stream bypasses network permissions. Clients never supply filesystem destinations for online backups. Keep private keys separate and give the service only required access. Encrypt volumes and independent backup copies under the site's key management process.
- Bind to loopback initially. Use firewall allowlists and isolate the management network before accepting other addresses. Browsers automatically present client credentials. Isolate administration profiles, avoid untrusted sites, allow only trusted origins operationally and review origin protections before external exposure. The embedded console uses same-origin scripts and a restrictive content security policy.
- Network, input and worker limits reduce resource use. They do not guarantee availability under hostile traffic. Monitor free space, clock error, backlogs, query cancellation, connection exhaustion and backup growth. Use independent network admission controls. A privileged host, storage that violates flush guarantees and loss of the only volume are outside the process-crash guarantee.
- Metadata revisions, correction provenance and runtime counters provide partial evidence. Comprehensive tamper-resistant administration auditing, independent application review, certificate revocation operations, clean-host ACL verification and power-loss tests remain open. No automatic trust reload or built-in disk encryption is assumed.

See the [installation guide](docs/release/INSTALL.md), [wire limits and error actions](docs/design/api-v2.md) and [release review](docs/release/checklist.md).
