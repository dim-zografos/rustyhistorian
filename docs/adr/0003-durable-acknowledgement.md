# ADR 0003 · Durable acknowledgement

**Status** Accepted by the product owner on 26 December 2026

**Decision** ForgeHistorian requires a recoverable local commit and query visibility for durable success. Demonstrate process-crash recovery in the prototype. Verify OS-crash and power-loss recovery under controlled conditions before a production durability claim.

## Context

HTTP replies can be lost. In-memory admission, operating-system buffering, file durability and query visibility are different milestones. A local node also cannot guarantee recovery after loss of its only disk. Native NTFS and ext4 require separate verification of durable data and metadata operations.

## Contract

For a new write, send a durable receipt only after the ordered batch commit including its retry records has crossed a verified local persistence boundary and a new authorized query can observe the retained samples. Use one durable success contract. A failed connection may conceal a committed result, and a client can retry stable identities to recover its receipt.

Demonstrate abrupt process termination under native Windows and Ubuntu in the prototype. Define the production envelope as process termination, OS crash, reboot and abrupt power loss on supported local filesystems and storage configurations that honor flushes. Require representative native evidence, document exact tested configurations, and state exclusions for drive or volume loss, deliberate tampering and faults outside that envelope. Backups and possible replication have their own recovery objectives.

## Alternatives and consequences

- Buffered success gives shorter response times but can lose accepted samples after host failure. Offering it would require a distinct contract, client handling and an explicit requirement.
- Counting only historic segment publication for success forces acknowledgement to wait for Parquet materialization. A local WAL permits earlier success with replayable state and requires a recoverable transaction, tested checkpoint and loss reporting.
- A replica or remote quorum changes the deployment and failure domain. Evaluate it when a customer requires host or disk loss tolerance.

Validate with an independent receipt oracle and abrupt faults before and after durable commit, snapshot publication, response, segment publication and journal reclamation. Prove zero loss of acknowledged retained measurements in the stated envelope and report any committed result whose response was interrupted. Verify startup, recovery idempotence, disk-full handling and damaged-state behavior.

[Storage design](../design/native-wal.md) · [Recovery tests](../../tests/README.md)
