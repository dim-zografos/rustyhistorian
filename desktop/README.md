# RustyHistorian Administration

Local desktop client for a running RustyHistorian service. The same Rust sources target Windows and Ubuntu graphical sessions. No browser, WebView, external site or display on the service process is required. This is a local development build. The published RC1 packages predate this client.

![Native Windows operator session with a disposable loopback historian](../docs/images/desktop.png)

## Build and start

Use the repository's [native toolchain](../docs/release/developer.md) and a graphical session with system fonts and OpenGL support. From the repository root run

```sh
cargo build --manifest-path desktop/Cargo.toml --locked
```

With the default Cargo output folder, open `desktop/target/debug/rustyhistorian-admin.exe` on Windows or `desktop/target/debug/rustyhistorian-admin` on Ubuntu. If a custom Cargo target directory is set, open the executable under its debug folder. Closing the window leaves the service running.

## Connect locally

1. Provision a [role-specific client certificate](../docs/design/api-v2.md) for a service listening on IPv4 loopback. Its server certificate needs an IP subject alternative name of `127.0.0.1`.
2. Copy [admin.example.json](admin.example.json) into a private, trusted local folder as `admin.json`. Set the service port and the three PEM file names. Keep these files together. Do not select server or CA private keys. Restrict key access to the intended desktop user.
3. Enter the profile path and choose **Connect**, or start the application with `--profile PATH`. Use **Disconnect** before switching identities. The optional `--probe PATH` checks the verified local service without opening a window. An operator probe also checks status and support for calendar retention. Other probes check health only.
4. Refresh to read a new snapshot. If a change times out, check the actual service state before repeating it.

| Profile role | Available actions |
|---|---|
| `operator` | Read progress, WAL and disk usage. Prepare a global retention change. |
| `tag_admin` | Search, create, update and retire tags. Updates and retirement require the captured revision. |
| `reader` | Compare ORIGINAL and LATEST for an authorized tag using UTC nanosecond bounds and an exclusive end. |
| `backup` | Request a named online backup in the configured service directory. |

The service checks certificate permissions for each action. Editing a role label grants no server rights. The desktop client cannot redirect a request to another host. It does not expose a local HTTP server or load external content.

## Retention

Choose **Retention** in an operator session. Enter 1 and select calendar months, or enter 10 and select calendar years. **Save settings draft** writes a new `retention.patch.json` beside the profile. It refuses to overwrite an existing file. Review the three fields, back up the historian and replace the corresponding settings in the service JSON. Keep exactly one positive period or use all nulls to stop future expiration. Validate the merged file with `rustyhistorian check-config server.json` before restarting the service. Confirm the new period in **Overview**. See [retention and compaction](../docs/operations.md#retention-and-compaction) before shortening it.

## Verification

Run `cargo test --manifest-path desktop/Cargo.toml --locked`. The [native smoke test](../tests/desktop-local.mjs) accepts a server executable, a desktop executable and an OpenSSL path. It generates short-lived synthetic identities and requires 1 GiB above the engineering reserve. Never use live credentials for screenshots or tests. Distribution builds must leave the optional screenshots feature disabled.
