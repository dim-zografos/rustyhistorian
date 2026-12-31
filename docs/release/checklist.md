# Stable release checklist

The [qualification report](qualification.md) records current scope. Verify these items for the exact release revision and binary hashes before promoting a stable version. The owner authorized an unsigned RC for isolated evaluation with separate [candidate gates](../adr/0037-release-packages.md#evaluation-release).

- [ ] Pass formatting, lint, locked builds, API and data integrity tests and dependency policy for the selected revision.
- [ ] Verify sustained unique durable throughput and recovery on the documented reference configuration. Preserve failed attempts. Recheck the benchmark whenever a release executable changes. Local Windows RC2 [half hour](daily-validation.md#audited-30-minutes-on-the-revised-windows-executable) and [hour](daily-validation.md#audited-hour-on-the-revised-windows-executable) passed for executable `7866b1b0…6770b`. Verify the exact distribution binary before checking this item.
- [ ] Verify the [native desktop console](../adr/0040-local-administration.md) and its isolated dependency inventory, headless service independence and role checks on Windows and Ubuntu.
- [ ] Verify fresh installation, service identities, configuration permissions, automatic startup, restart, backup, update, rollback and removal without loss on each native target.
- [ ] Restore native Windows and Linux backups in both directions and reconcile original and corrected values, quality and tag state.
- [ ] Qualify real disk exhaustion, synchronization failure, unexpected shutdown and storage faults on authorized disposable equipment.
- [ ] Resolve security, vulnerability reporting, ownership, third-party notices, trademark, signing and dependency review.
- [ ] Verify the protected release revision, reproducible inventory, installable and portable payloads, checksums and SBOM. Review the [release notes](rc2.md) and applicable signatures before opening distribution.
