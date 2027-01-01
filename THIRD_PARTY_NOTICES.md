# RustyHistorian third-party notices

RustyHistorian's original code and documentation are licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) and [AUTHORS.md](AUTHORS.md). Third-party works retain their own terms and attribution. Each native bundle includes a target-specific CycloneDX inventory and THIRD-PARTY-LICENSES.txt. Inspect the selected features, native sources, build tools and actual runtime dependencies before redistribution.

## Dependency and artifact inventory

The initial engine uses `rusqlite` (MIT), bundled SQLite (public domain), Serde and serde_json (MIT OR Apache-2.0), and `thiserror` (MIT OR Apache-2.0). The application test harness uses `tempfile` (MIT OR Apache-2.0). The [application lockfile](Cargo.lock) records exact resolved versions and registry checksums. [rusqlite license](https://github.com/rusqlite/rusqlite/blob/v0.44.0/LICENSE) · [SQLite copyright](https://www.sqlite.org/copyright.html)

Immutable historical encoding uses Arrow Rust and Parquet (Apache-2.0), the bundled Zstandard codec, and RustCrypto SHA-256 through `sha2` (MIT OR Apache-2.0) for segment integrity. Verify the Zstandard source notices and its selected licensing option when assembling an artifact. [Arrow and Parquet license](https://github.com/apache/arrow-rs/blob/60.2.0/LICENSE.txt) · [sha2 source](https://docs.rs/crate/sha2/0.10.9)

Historical query execution uses Apache DataFusion (Apache-2.0) and the Tokio runtime (MIT). [DataFusion license](https://github.com/apache/datafusion/blob/56.0.0/LICENSE.txt) · [Tokio license](https://github.com/tokio-rs/tokio/blob/tokio-1.55.0/LICENSE)

The exact sample-aggregate accumulator uses `num-bigint` 0.5.1 (MIT OR Apache-2.0), which is already in the Arrow dependency graph. [Pinned package](https://crates.io/crates/num-bigint/0.5.1)

The HTTPS interface uses Axum 0.8.9, Hyper 1.13.1 and Hyper-util 0.1.22 (MIT), Rustls 0.23.49 (Apache-2.0 OR ISC OR MIT) and Tokio-rustls 0.26.6 (MIT OR Apache-2.0). The provider uses `aws-lc-rs` 1.20.0 (ISC AND (Apache-2.0 OR ISC)) with `aws-lc-sys` 0.48.0. Preserve the applicable AWS-LC and bundled native licenses and source notices for the actual build, including any assembler object provenance. The integration test uses rcgen 0.14.12 (MIT OR Apache-2.0) to generate ephemeral certificate fixtures. [Axum source](https://docs.rs/crate/axum/0.8.9) · [Hyper release](https://github.com/hyperium/hyper/releases/tag/v1.13.1) · [Rustls source](https://docs.rs/crate/rustls/0.23.49) · [AWS-LC sys package](https://docs.rs/crate/aws-lc-sys/0.48.0)

Free-space checks use `fs4` 1.1.1 and UTC retention arithmetic uses `time` 0.3.55. Both are dual-licensed MIT OR Apache-2.0. Default features are disabled for these direct dependencies.

Native service lifecycle uses `windows-service` 0.8.1 on Windows and `sd-notify` 0.5.0 on Linux, both MIT OR Apache-2.0. [Windows service package](https://crates.io/crates/windows-service/0.8.1) · [systemd notification package](https://crates.io/crates/sd-notify/0.5.0)

Generate and review the dependency graph and SBOM for each release target. Include the applicable license and notice texts, copyright notices and native bundled libraries in the release artifact as required. Keep the development-only dependency probe and tools identifiable in a separate inventory. See the [commercial dependency policy](docs/dependency-policy.md).

## Desktop application

The Windows client uses wgpu 30.0.2 (MIT OR Apache-2.0) with the operating system's Direct3D 12, DirectComposition and FXC components. The Ubuntu client uses the system OpenGL stack. No graphics drivers or shader compiler binaries are distributed.

The [desktop lockfile](desktop/Cargo.lock) is independent of the service graph. The client uses egui and eframe 0.38.1 (MIT OR Apache-2.0), native platform graphics and system fonts. The QA-only screenshot encoder uses image 0.25.10. The native bundles include both locked Cargo graphs in the CycloneDX inventory and third-party texts. Where a desktop crate omits a separate license text, the inventory selects Apache-2.0 only for explicitly reviewed versions permitting that option. The Boost Software License for clipboard-win is reproduced from the matching license supplied with error-code 3.4.1. The installer uses Windows system APIs and the installed .NET Framework.

## Candidate packages

The package inventory includes available Cargo license and notice files, the Rust bindings' bundled AWS-LC and Zstandard licenses, and the supplemental texts for two crates without root license files. The source revisions come from each locked crate's cargo_vcs_info metadata.

- alloc-stdlib 0.3.0, copyright 2016 Dropbox, Inc. [Upstream BSD-3-Clause text](https://raw.githubusercontent.com/dropbox/rust-alloc-no-stdlib/0a81fd6928ea3b33c8cd484aa4575d50ffb98012/LICENSE).
- flatbuffers 25.12.19, copyright 2018 Google Inc. [Upstream Apache-2.0 text](https://raw.githubusercontent.com/google/flatbuffers/7e163021e59cca4f8e1e35a7c828b5c6b7915953/LICENSE).

The Windows package uses operating-system tools to produce the installer. No Windows Installer engine, Visual C++ redistributable, OpenSSL utility or GitHub Action is bundled. Ubuntu packaging uses distribution tools. Check system runtime availability separately. License texts in the dependency inventory apply to third-party material. The Apache-2.0 grant for original RustyHistorian work leaves those terms unchanged.
