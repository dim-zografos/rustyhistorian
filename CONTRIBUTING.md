# Contributing to RustyHistorian

RustyHistorian is licensed under [Apache-2.0](LICENSE). Contributions intentionally submitted for inclusion are offered under the same license unless explicitly stated otherwise. You retain your copyright. No copyright assignment or CLA is required. Confirm your right to submit the work, including any employer permissions. Identify third-party material, its source and terms before review. Security reports follow [SECURITY.md](SECURITY.md).

Use your preferred public name and a suitable commit address. Credit co-authors with permission. Preserve existing notices. For a new source file include your own copyright year and name and an `SPDX-License-Identifier: Apache-2.0` comment following any required interpreter directive.

## Local workflow

1. Read the [engineering guide](AGENTS.md), [current architecture](docs/design/architecture.md) and [developer setup](docs/release/developer.md). Start from a reviewed revision. Keep a single concern per change.
2. Record expected behavior and write a failing test. Preserve nanoseconds, quality, provenance, acknowledgements and both history versions. Include a crash, corruption or negative authorization case when relevant.
3. Prefer small idiomatic Rust changes with explicit bounds, error paths and clear module ownership. Explain a new dependency's need, platform support, license and advisories. Record compatibility and recovery changes in an ADR. Never weaken a reliability gate to improve results.
4. Format, lint, test and verify documentation. State which native targets ran and which did not. Use reproducible, redacted measurements with an independent recovery check.
5. Provide rationale and risks, targeted tests and upgrade or rollback notes. Declare authorship, licenses and asset provenance. Never include third-party implementation code without documented rights, private keys, internal installation details, customer exports, raw labs or unapproved binaries.

Use the issue templates for non-sensitive reports when public collaboration opens. Maintainers review behavior, security, durability, licensing and release evidence before merging.
