# What belongs in RustyHistorian Administration

**Design review, 30 December 2026.** The local candidate implements the navigation and role selection below. Some service data and host actions remain outside this build. [Current desktop behavior](../../desktop/README.md), [HTTP v2](api-v2.md) and [the local client decision](../adr/0040-local-administration.md) describe what exists.

## Purpose

An engineer should be able to configure what gets recorded, confirm whether the historian can keep recording, and protect the stored data. The service runs with this window closed. Keep historical exploration and charts in RustyQuery. Cross-product logs, subscriptions and notifications belong to the separate logger. A local failure that prevents a requested action still needs a clear explanation here.

The desktop client starts on the primary role's home page. Explicitly configured additional certificates make other sections available without switching profiles. Each action uses a single identity.

## Navigation

| Destination | What the user needs to decide | Main view | Current boundary |
|---|---|---|---|
| Overview | Can I record and is archiving keeping up? | Service reachability, writer state, data awaiting archive, free space, effective retention and time of last successful refresh | Operator status exists. A true last-write timestamp, per-source freshness and latest verified backup require additional evidence. |
| Tags | What am I recording and under which rule? | Searchable rows with name, type, unit, source, recording policy and active state. Open a row for ID, description, revision and edit actions. | Tag admin can search active names, create, update metadata and retire. Show only real fields. Live recording is editable in Properties. Source labels, bulk edits and a retired-tag directory need API work. |
| Sources | Where does each measurement come from? | Registered source, epoch, associated tags and allowed writer identity. Include a last reception time only if measured. | Registration is a trusted local command. The desktop view groups active tags by source ID. No source-list or per-source activity endpoint exists. Do not infer connectivity from a quiet tag. |
| Storage & retention | How long is history kept and can the next write fit? | Free space, protected reserve, archive size, pending observations, one global lifetime and the effective earliest accepted event time. Open details for WAL and catalogue sizes. | Operator status and a local settings draft exist. A large write may fail before the absolute reserve is reached. The cutoff marks a lower bound. There may be no measurement at that instant. |
| Backups | Can I recover this configuration and data? | Create named backup, show the result, cut and copied bytes. Separate completed capture from verified restore. | Backup permission creates a capture. A backup list, validation history and schedules do not exist. Restore remains an offline action into a fresh directory. |
| Settings | Which instance and identity am I using? | Local profile, role, certificate validity, service settings and an advanced diagnostics section. Keep About and version here. | One certificate per configured role. Expiry details remain outside this view. Trusted host actions handle private keys, client authorization, service configuration and restart. |

Show only actions authorized for the current identity. Use the first authorized destination on startup. A tag administrator should land on Tags, a backup identity on Backups, and an operator on Overview. A reader can inspect a small, read-only sample table to validate timestamps, quality and ORIGINAL versus LATEST. Keep it secondary. Do not imply that a tag administrator can read measurements or that a reader can edit history.

## Main workflows

1. **Open the application.** When a trusted profile is configured, load it and check the local service. Request a profile only during setup or when it needs attention. Distinguish an unavailable service from a bad certificate and a permission denial. Never open a second engine or create an empty store when a connection fails.
2. **Verify ingestion.** Distinguish ready, accepting new writes, idle, stopped for space, recovery required and unknown. A successful health check proves reachability only. Show the time of the last successful observation of state. Clear or label stale data after a failed refresh. Never present retries as fresh production.
3. **Configure a tag.** Search by name. Open its properties, change only permitted fields and submit the captured revision. On conflict, show what needs reloading. Retirement requires confirmation and explains that existing history remains. Configure live recording and heartbeat in the same editor. Keep ordinary ingestion lossless.
4. **Change global retention.** Choose unlimited, calendar months, calendar years or a fixed duration. The desktop shows the active cutoff in UTC nanoseconds and warns before shortening the period. A proposed cutoff preview still needs a service clock. A draft awaits activation. Review, back up, validate the merged file, restart and read the effective setting again. Disabling expiry never revives expired history. Low disk space never shortens the policy.
5. **Handle a stopped writer.** Show an inline reason and the last confirmed state. Refused observations receive no success receipt. The collector retains unconfirmed data for safe retry. Preserve reads and retained replay evidence. Show no busy loop, notification feed or implicit cleanup command.
6. **Protect and recover.** Require a unique backup name. After an interrupted request, verify its outcome instead of auto-repeating it. Never offer an in-place restore over the running store.

## Window structure

Use a compact charcoal workspace with a slightly translucent title bar and navigation, a denser data surface and opaque labels. Use the orange from the [product mark](../../assets/brand/mark.svg) (`#FF602E`) for navigation, profile and section icons. Keep the existing selection, action and status colors. Keep native controls and original RustyHistorian artwork. The [Windows gallery](../../desktop/README.md) shows the implementation.

- **Top bar** — a single draggable title bar identifies RustyHistorian Administration. Keep section navigation in the sidebar. Offer search only in Tags and Data sources, refresh on snapshot views, and profile actions under the active role. The empty area and the wordmark support dragging and double-click to maximize or restore. Switching profiles is available after the current action completes. It clears the previous session's data, edits and drafts. Closing the window never changes the service.
- **Left navigation** — short labels and small distinct icons. Hide unavailable destinations. Merge Storage and Retention. Avoid tabs or file-management controls without a historian task.
- **Main area** — a clear state summary or compact, sortable rows. Open properties for the selected item. Keep changes and validation close to the fields. Respect display scaling and keyboard navigation. Provide text labels for state, independent of color.
- **Status bar** — last successful refresh, item count or selected tag and local instance. Show the local endpoint with the current role. Show commit sequences, query timing, queue capacities, worker counts and file internals only in technical details.

No universal administrator role is implied. HTTPS over IPv4 loopback remains the client transport. Every request is authenticated independently. There is no long-lived operator connection to disconnect. Profile management is a local credential choice.

## Review criteria and remaining qualification

- Launching with a valid profile needs no connect or disconnect ceremony. Closing the console during ingestion leaves the service and its receipts intact.
- A disconnected service cannot show a fresh green state. A read-only identity cannot mutate a tag, request a backup or reveal unauthorized tag names.
- A profile switch cannot leak prior measurements, metadata, paths, drafts or late responses to another identity.
- One month and ten years are understandable without converting to seconds. The interface distinguishes an unsaved draft, a pending restart and a confirmed active period.
- A user can find the cause of refused writes, identify the applicable storage limit and distinguish a successful backup from a tested recovery.
- Verify representative operator, tag administrator, reader and backup workflows on Windows and Ubuntu, with narrow windows and increased display scaling, before claiming desktop support.
