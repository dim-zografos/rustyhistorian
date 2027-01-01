# ADR 0040 · Native, local administration

The owner selected a separate desktop client for Windows and Ubuntu, with no browser, WebView, graphs or notification service. This supersedes the earlier embedded-web requirement for the primary administration workflow. The historian continues to run independently as a service. External integrations retain their existing HTTP v2 interfaces.

## Boundary

The desktop process owns no database handles, file locks or service credentials. It opens a single IPv4 loopback connection per action, verifies the server certificate against the chosen CA and IP, and presents the role-specific client certificate. No discovery, proxy, redirects, remote profile URL, persistent bearer token, automatic change retries or network asset loading. A role string selects controls. The service remains the authorization authority. Limit to one outstanding operation, cap credential files and responses, and keep network waits off the rendering thread.

The operator can prepare an explicit three-field retention draft. A host administrator controls review, activation and the service restart. No elevation, trust installation, automatic data deletion, online restore or write to the active server file. A successful backup can be restored only to a separate directory. Keep certificate profiles and keys in protected local folders.

## Profile selection and navigation

On launch, read the current user's trusted local profile or an explicit file override. Never discover profiles by searching the working directory. Opening a profile performs a read. No certificate is provisioned implicitly. The primary identity determines the landing page. An optional list of distinct roles supplies additional key pairs with the same port and CA. Opening a destination selects its own identity without granting or combining permissions on the server. An operator snapshot supplies service details in Settings when available. Health alone cannot establish role authorization.

Changing profiles waits for the current action to finish and drops client handles, responses, drafts, filters and text edit history. The service has no lasting desktop session to disconnect. Closing a window may leave a submitted operation with an unknown outcome. Inspect the service before repeating a change.

## Technology

Use [eframe](https://github.com/emilk/egui/blob/main/crates/eframe/README.md), [egui](https://github.com/emilk/egui) and system fonts for the shared native UI. Reuse Hyper, Tokio and Rustls from the service stack. Separate workspaces keep graphics dependencies out of the service executable. The distribution inventory covers both binaries.

1 January 2027 · The [installed Windows test](../release/installed-rc2.md#windows-launch-diagnosis) exposed an OpenGL version requirement on a server with a functioning desktop and a healthy historian. Keep OpenGL on Linux with X11 and Wayland. On Windows select eframe's wgpu backend with only Direct3D 12, the system FXC shader compiler and a DirectComposition visual for per-pixel alpha. Allow system adapter selection including software rendering. This increases the Windows graphics dependency graph but avoids installing another driver or bundling a graphics runtime. Test on hardware and hosted displays separately. A capture validates the application surface, while compositor transparency still requires visual inspection.

Engineering builds can render a synthetic operator window and save its pixels to a fresh path. Exclude capture support from distributed builds. The installed wizard must independently launch the actual packaged client, close it normally and confirm that the service continues to accept measurements.

## Release gate

Verify desktop rendering, accessibility, keyboard input, display scaling, font coverage, disconnection, role denial and service independence separately on each target. Review graphics dependencies and license notices before bundling. Existing HTTP v2 web assets remain available to older tools during validation. No desktop session is required for server startup, ingestion, maintenance or recovery.
