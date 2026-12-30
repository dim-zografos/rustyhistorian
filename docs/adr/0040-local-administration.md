# ADR 0040 · Native, local administration

The owner selected a separate desktop client for Windows and Ubuntu, with no browser, WebView, graphs or notification service. This supersedes the earlier embedded-web requirement for the primary administration workflow. The historian continues to run independently as a service. External integrations retain their existing HTTP v2 interfaces.

## Boundary

The desktop process owns no database handles, file locks or service credentials. It opens a single IPv4 loopback connection per action, verifies the server certificate against the chosen CA and IP, and presents the role-specific client certificate. No discovery, proxy, redirects, remote profile URL, persistent bearer token, automatic change retries or network asset loading. A role string selects controls. The service remains the authorization authority. Limit to one outstanding operation, cap credential files and responses, and keep network waits off the rendering thread.

The operator can prepare an explicit three-field retention draft. A host administrator controls review, activation and the service restart. No elevation, trust installation, automatic data deletion, online restore or write to the active server file. A successful backup can be restored only to a separate directory. Keep certificate profiles and keys in protected local folders.

## Technology

Use the [native eframe backend](https://github.com/emilk/egui/blob/main/crates/eframe/README.md) with [egui](https://github.com/emilk/egui), OpenGL, system fonts and Linux X11 and Wayland support. This supports a shared Rust UI and a separate, headless service build. A browser shell would require a web engine. An OS-specific toolkit would split the UI. Reuse Hyper, Tokio and Rustls from the service stack. A separate Cargo workspace and lockfile keep GUI dependencies out of the service and its SBOM. The screenshot-only build flag is for synthetic visual verification.

## Release gate

Verify desktop rendering, accessibility, keyboard input, display scaling, font coverage, disconnection, role denial and service independence separately on each target. Review graphics dependencies and license notices before bundling. Existing HTTP v2 web assets remain available to older tools during validation. No desktop session is required for server startup, ingestion, maintenance or recovery.
