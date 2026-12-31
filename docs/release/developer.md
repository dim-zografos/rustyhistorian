# Build, test and package

Use a native x86-64 checkout without credentials in the tree. Rustup reads rust-toolchain.toml. Install the pinned toolchain with rustfmt and Clippy. Use Node 26.15.1, OpenSSL with TLS 1.3, Git, just and the reviewed cargo-deny 0.22.3 and cargo-audit 0.23.0. No JavaScript dependency installation is needed for the browser assets, quickstart or workload generator.

- **Windows** needs PowerShell 7.5+, Visual Studio Build Tools with the x64 MSVC toolchain and Windows SDK, CMake, NASM and an available native linker. Use a developer shell. Set up OpenSSL separately or pass the absolute path to the Git for Windows OpenSSL executable. The project's optional .tools environment is local only. External checkouts should use their own installed tools.
- **Ubuntu 24.04** needs build-essential, ca-certificates, clang, cmake, git, nasm, openssl, pkg-config, curl, python3, dpkg-dev and rustup. Run Bash on native Linux. Use a local filesystem. Do not mix target directories across platforms.

## Reproduce the checks

From the repository root run each command and stop on failure. Use a single Cargo job on constrained machines. Run the compatibility probe separately. Budget additional disk and memory for linking DataFusion. Keep tests and builds out of timed qualification.

```sh
cargo fetch --locked
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace -j 1
cargo test --locked --manifest-path tools/compatibility/Cargo.toml -j 1
cargo deny --locked check
cargo audit --file Cargo.lock
node scripts/check-docs.mjs
node scripts/api-contract.mjs
node --test tests/*.test.mjs benchmarks/harness/*.test.mjs
just repo-check
cargo build --locked --release -j 1
```

Append .exe on Windows. The following commands create synthetic local labs. Supply a second argument for an explicit OpenSSL path. Protect lab directories and ephemeral keys. Never point a fixture at an existing service or business data.

```sh
node examples/quickstart.mjs target/release/rustyhistorian
node tests/service-fixture-smoke.mjs target/release/rustyhistorian
```

For a cross-check using PEM clients append the OpenSSL path and `--clients` to the quickstart command. Use RH_CURL and RH_PYTHON for the absolute paths of a curl build with OpenSSL or LibreSSL and Python 3. Windows Schannel curl did not accept these ephemeral credentials. No machine trust change is required.

The example verifies all JSON routes using actual mTLS, a single original, deduplicated replay, out-of-order bulk submission, occurrence import, point and span revisions, access denials, online backup and cold restore. It deliberately terminates only its own foreground processes. The contract check covers the schema subset used by this project's generator. Review semantics independently. Regenerate after an approved API change with `node scripts/api-contract.mjs --write`.

See the [workload record](../../benchmarks/release-candidate.md), [native fixtures](../../tests/README.md), [development guide](../../CONTRIBUTING.md) and [release decision](../adr/0036-v1-release.md). For an isolated release checkout perform the [release checks](checklist.md) before upload.

## Candidate assembly

Use a fresh shell and a separate output tree for each candidate. For the private candidate build, replace the ordinary release build above with the following commands in PowerShell 7.5+ on Windows or the native workflow runner. First fetch locked dependencies. Never reuse the artifact from an earlier build without checking its provenance.

```powershell
cargo fetch --locked
cargo fetch --manifest-path desktop/Cargo.toml --locked
. ./scripts/Set-ReleasePaths.ps1
cargo build --offline --locked --release --jobs 1 --bin rustyhistorian
cargo build --offline --locked --release --jobs 1 --manifest-path desktop/Cargo.toml
```

The [build script](../../scripts/Set-ReleasePaths.ps1) sets environment variables for the current process. It remaps Rust sources under the checkout, home and Cargo home, disables incremental compilation and adds MSVC path mapping for native dependencies. On Windows choose roots without whitespace and use an MSVC toolset supporting the experimental deterministic option and path mapping. Check compiler diagnostics. The Ubuntu command in a Bash-only shell can use a fresh sanitized build account and `RUSTFLAGS="--remap-path-prefix=$HOME=build-home --remap-path-prefix=$PWD=rustyhistorian"` with whitespace-free paths and the default Cargo home. Confirm the result on each platform.

Build once with Cargo release settings. On Windows run `pwsh -File installers/windows/package.ps1`. On native Ubuntu set `RUSTYHISTORIAN_DEB_EMAIL` to a verified public maintainer address approved by the owner before running `bash installers/linux/package.sh`. The value will be embedded in the DEB. Start in a clean checkout with a new output directory. Windows accepts explicit -Binary, -Admin and -Directory paths. Ubuntu accepts a server path and destination and reads Administration from desktop/target/release. Leave CARGO_TARGET_DIR unset when using the default locations. The Windows builder needs the x64 .NET Framework compiler, Windows SDK resource compiler, MakeCab and Windows Installer COM. Paths for cabinet staging must be ASCII. Ship only verified files directly under dist/windows or dist/linux. Keep sibling staging and extraction checks private. Do not sign local previews or upload them.

The scripts capture a target-specific CycloneDX 1.5 Cargo dependency graph, including build tools in the graph and excluding dev-only edges. They collect available root licenses and specific bundled native texts. Review missing, generated, nested, compiler runtime and system library obligations separately. Inventory does not establish legal compliance. Run `node scripts/verify-package.mjs dist/windows --clean-paths` or use dist/linux on Ubuntu, only on the fresh, trusted local build. The check starts the packaged executable for its version. Verify the SHA-256 manifest, source commit, binary version, dependency lock, compiler and target. The strict switch rejects known ASCII and UTF-16LE path markers in every manifest member. Review binary diagnostics and extracted payloads independently. Patterns can miss aliases, alternative encodings, different casing and paths from other accounts. A matching hash proves equality to a trusted manifest only. MSI package GUIDs, timestamps, toolchain paths and compression can differ across builds. Reproducible procedure does not imply byte-identical packages.

The [engineering workflow](../../.github/workflows/engineering.yml) covers change validation. The separate [candidate workflow](../../.github/workflows/candidate.yml) uses [manual dispatch on a protected tag](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_dispatch). The workflow must exist on the default branch. For this candidate the only eligible reference is `refs/tags/v1.0.0-rc.2`. The checkout SHA, dispatched revision, Cargo version and HTTP specification must match. A release manager must review the source, restrict tag creation and changes, and verify tag provenance separately. Passing this check does not authenticate a signer. There is no release publication job, repository write permission or Authenticode key. Only the optional provenance job can obtain an OIDC token and write attestations. Do not dispatch it without authority to transfer artifacts. Verify trusted branch and tag protection and artifact access before use. Caches are confined to downloaded crate archives in ordinary checks. Never reuse PR binaries for releases.

Before stable delivery, verify the resulting packages in clean installed labs. For promotion rebuild from a reviewed version, update all package identities and metadata together, run both workflows, attach a provenance record and sign the contents and manifest using separately approved protected credentials. Use the approved Apache-2.0 terms and obtain explicit owner approval for publishing the repository and each external release. A failed gate blocks promotion.

## Signing rehearsal for a future approved Windows release

Current RC artifacts are unsigned. The candidate gate rejects a switch to stable. For a future approved build use a restricted signing job and non-exportable organization key, one reviewed digest at a time. Never place a key, password or token in the tree, process arguments or build logs.

1. Record source and toolchain provenance and inspect the unsigned inputs. Use [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) with the approved code-signing certificate, SHA-256 file digest and approved RFC 3161 timestamp service with SHA-256 timestamp digest. Sign executable and PowerShell payloads before packaging.
2. Check signer identity, trust chain, revocation and timestamp with `signtool verify /pa /v` and the PowerShell signature verifier on a clean host. Fail on any warning, missing timestamp or unexpected identity. Update build metadata for the signing stage only after verification.
3. Rebuild the MSI and ZIP with signed payloads, sign and timestamp the MSI and verify the extracted bytes. Generate final SHA-256 checksums after signing. Authenticate the manifest separately. Repeat installed tests and qualify the exact executable digest for distribution. Keep the unsigned candidate and its measurements separate.

Review each [Dependabot](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference) change to the workspace, compatibility probe or pinned actions. Require compatibility, license, notice and feature checks. Do not auto-merge dependency updates.

## Private cross-platform workflow

After packaging, stage only the intended downloads with `node scripts/release-assets.mjs dist/windows dist/delivery-windows` or `node scripts/release-assets.mjs dist/linux dist/delivery-linux` on the corresponding native host. Use a fresh output directory. The script runs the full package checks, copies four files with collision-free names and calculates the download checksums. The internal SHA256SUMS covers the expanded payload as well. Keep that folder separate from the [review set](rc2.md). No signing, publication or remote access occurs in this step.

The owner for the candidate is `dim-zografos`. Require protected tag rules and a `candidate-review` environment that allows only individually reviewed version tags. Set the public DEB contact as an environment variable under the same name as the packaging input. Restrict the optional `native-windows-lab` environment to protected main on an isolated runner.

The optional [attest action](https://github.com/actions/attest/commit/1e69f48acb82d1966a394da916b4c1698aa569d6) is pinned at v4.2.2, MIT, workflow-only. The `attest` dispatch input defaults to false. Require owner approval of disclosure and the separate `candidate-attestation` environment before using it. After both native exchanges and all three [installed checks](../../tests/installed-candidate.md), a separate job reads the same-run bundle, checks all hashes and requests [GitHub provenance](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) for the archives, executable and accompanying files. It has read access to contents and Actions, and write permissions for the identity token and attestations only. Artifact storage records are disabled. Recheck availability for the repository plan. Validate the downloaded bytes against the approved repository and workflow identity. Windows Authenticode verification remains separate. No attestation has been issued.

The package job also runs the synthetic client, file limit and certificate rotation checks. It uploads a separate synthetic exchange fixture for one day. It contains expected rows and backup data, never the source lab, local configuration or credentials. In the follow-up jobs each platform downloads its own distribution and the opposite platform's generated fixture from that same run. The job verifies the manifest, packaging commit and executable before a native restore and exact comparison. File mode restoration only applies to the downloaded Linux executable. [Download Artifact 8.0.2](https://github.com/actions/download-artifact/commit/9000827ccba6bdab643e8b6fd33ac0654aef8333) is a pinned CI-only tool under [MIT terms](https://github.com/actions/download-artifact/blob/v8.0.2/LICENSE). No new engine dependency.

Dispatch needs explicit approval for both source and artifact transfer. Review protected tag provenance, runner trust, artifact access and grants first. No remote run is implied by workflow syntax checks. The Windows 2022 and Ubuntu runner exchange does not qualify an installed or physical host.
