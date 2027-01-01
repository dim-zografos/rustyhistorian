# RustyHistorian Administration

Local desktop client for a running RustyHistorian service. The same Rust sources target Windows and Ubuntu graphical sessions. No browser, WebView, external site or display on the service process is required. RC2 packages include the client. The published RC1 packages predate it. Use the installed shortcut and [local setup guide](../docs/release/INSTALL.md) for automatic profile selection.

![Native Windows operator session with a disposable loopback historian](../docs/images/desktop.png)

[First launch](../docs/images/desktop-setup.png) · [Tags](../docs/images/desktop-tags.png) · [Properties](../docs/images/desktop-properties.png) · [Data sources](../docs/images/desktop-sources.png) · [Storage & retention](../docs/images/desktop-storage.png) · [Backups](../docs/images/desktop-backup.png) · [Sample inspection](../docs/images/desktop-history.png) · [Settings](../docs/images/desktop-settings.png)

## Build and start

Use the repository's [native toolchain](../docs/release/developer.md) and a graphical session with system fonts. Windows uses Direct3D 12 with DirectComposition. Ubuntu uses OpenGL on X11 or Wayland. From the repository root run

```sh
cargo build --manifest-path desktop/Cargo.toml --locked
```

With the default Cargo output folder, open `desktop/target/debug/rustyhistorian-admin.exe` on Windows or `desktop/target/debug/rustyhistorian-admin` on Ubuntu. If a custom Cargo target directory is set, open the executable under its debug folder. Closing the window leaves the service running.

## Connect locally

1. Provision a [role-specific client certificate](../docs/design/api-v2.md) for a service listening on IPv4 loopback. Its server certificate needs an IP subject alternative name of `127.0.0.1`.
2. Save [admin.example.json](admin.example.json) as `admin.json` in the user's private local configuration folder. On Windows use `%LOCALAPPDATA%\RustyHistorian`. On Ubuntu use `$XDG_CONFIG_HOME/rustyhistorian` or `~/.config/rustyhistorian` when the variable is unset or relative.
3. Set the port and three PEM file names. Keep the CA certificate, client certificate and matching client key beside the profile. Grant key access only to the intended user. Keep server and CA private keys out of this folder.
4. Launch the application. It reads the default profile and contacts the local service. With no profile it opens setup. To use a different file, choose **Change profile** from the role menu in the title bar or launch with `--profile PATH`. These choices do not replace the default. Use `--probe` or `--probe PATH` to check the primary identity without a window. Operator probes request status and check retention support. Other probes check health only.
5. Use the refresh icon beside the role menu for a new snapshot. The footer shows the age of the last response. Check the service before repeating a change after an interruption.

The primary role determines the first page. To use several roles from one window, add an optional `additional` field to the same JSON object. Include only separately authorized identities. Each role may occur once. For example, an operator with tag administration and backup credentials can use

```json
{
  "role": "operator",
  "port": 8086,
  "ca": "ca.pem",
  "certificate": "operator.pem",
  "key": "operator.key",
  "additional": [
    {"role": "tag_admin", "certificate": "tag_admin.pem", "key": "tag_admin.key"},
    {"role": "backup", "certificate": "backup.pem", "key": "backup.key"}
  ]
}
```

| Profile role | Available actions |
|---|---|
| `operator` | Read progress, WAL and disk usage. Prepare a global retention change. |
| `tag_admin` | Search active tags, inspect sources, create, update and retire tags. Changes require the captured revision. |
| `reader` | Compare ORIGINAL and LATEST for an authorized tag using UTC nanosecond bounds and an exclusive end. |
| `backup` | Request a named online backup in the configured service directory. |

The service checks certificate permissions for each action. Editing a role label grants no server rights. The desktop client cannot redirect a request to another host. It does not expose a local HTTP server or load external content.

In **Tags → Properties**, set **Live recording** and the optional heartbeat in milliseconds. Numeric delta modes require a numeric tag. Save the captured revision together with any metadata changes. Collectors must opt into [live recording](../docs/design/api-v2.md#live-recording). Ordinary batch writes, backfills and corrections remain lossless.

The title bar shows tag search only in **Tags** and **Data sources**. Press Enter or click the magnifier to search. Clear the field with the × button to return to all matches. Narrow searches above 256 matches. Select a row and choose **Properties** or double-click it to edit. **Data sources** groups the current active tag matches by source ID. Selecting a source opens those tags. This view cannot establish collector connectivity or list sources with no matches.

**Sample inspection** is a bounded table for checking a tag at one historical cut. Use **Backups** to request a capture. Verify recovery separately with the [restore procedure](../docs/design/backup-restore.md).

## Retention

Choose **Storage & retention** in an operator session. Enter 1 and select calendar months, or enter 10 and select calendar years. **Save settings draft** writes a new `retention.patch.json` beside the profile. It refuses to overwrite an existing file. Review the three fields, back up the historian and replace the corresponding settings in the service JSON. Keep exactly one positive period or use all nulls to stop future expiration. Validate the merged file with `rustyhistorian check-config server.json` before restarting the service. Confirm the new period in **Overview**. See [retention and compaction](../docs/operations.md#retention-and-compaction) before shortening it.

## Verification

Run `cargo test --manifest-path desktop/Cargo.toml --locked`. The [native smoke test](../tests/desktop-local.mjs) accepts a server executable, a desktop executable and an OpenSSL path. It generates short-lived synthetic identities and requires 1 GiB above the engineering reserve. Never use live credentials for screenshots or tests. Distribution builds must leave the optional screenshots feature disabled.

For visual QA, build the desktop client with `--features screenshots` and pass a fresh output directory as the fourth argument to the smoke test. Use a graphical session with 100% scaling for the 1180 × 730 documentation set. The test captures only the rendered client area. The background uses approximately 89% opacity in navigation and 91% in the main table. Text remains opaque. Desktop composition and display features determine the final appearance.
