# Engineering guide

RustyHistorian is a standalone Rust historian created by Dimitrios Zografos. First-party code is licensed under Apache-2.0. Follow [CONTRIBUTING.md](CONTRIBUTING.md) and the [build guide](docs/release/developer.md).

- Keep the native WAL as the only measurement journal. SQLite stores catalogue and coordination state. Use [the durability contract](docs/adr/0003-durable-acknowledgement.md) and preserve the synchronized witness and the visibility of accepted data across restart.
- Resolve ORIGINAL and LATEST at one authorized commit cut. Preserve source time, reception time, quality and provenance. Never discard an acknowledged correction or silently reinterpret an incompatible store.
- Share the engine across native Windows and Linux. Put service and platform behavior behind explicit interfaces. No unattended conversion, privilege changes or production tests.
- Write a failing test for new behavior and verify recovery, backup, bounds and service behavior where affected. Run locked builds, formatting, Clippy, tests, dependency policy and documentation checks. Use synthetic data on isolated hosts.
- Keep generated packages and local credentials out of Git. Document measured results separately from estimates. A build or diagnostic screen alone cannot qualify a platform. Follow the [release checklist](docs/release/checklist.md).
