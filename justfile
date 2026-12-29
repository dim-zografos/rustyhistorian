set windows-shell := ["powershell.exe", "-NoProfile", "-Command"]

# List repository and future workspace commands.
default:
    @just --list

# Check whitespace in tracked unstaged and staged changes.
[group('repository')]
repo-check:
    git diff --check
    git diff --cached --check

# Test the benchmark scheduler and evidence rules.
[group('repository')]
harness-check:
    node --test benchmarks/harness/*.test.mjs

# Exercise Arrow, Parquet codecs, and DataFusion on the current host.
[group('repository')]
compatibility:
    cargo test --locked --manifest-path tools/compatibility/Cargo.toml

# Build the workspace using its committed lockfile.
[group('requires Cargo workspace')]
build:
    cargo build --workspace --locked

# Format the workspace in place.
[group('requires Cargo workspace')]
fmt:
    cargo fmt --all

# Check formatting without editing files.
[group('requires Cargo workspace')]
fmt-check:
    cargo fmt --all -- --check

# Run Clippy on workspace targets.
[group('requires Cargo workspace')]
lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Run workspace unit and integration tests.
[group('requires Cargo workspace')]
test:
    cargo nextest run --workspace --locked

# Run documentation tests after a library target is present.
[group('requires Cargo library target')]
test-doc:
    cargo test --workspace --doc --locked

# Audit the committed Cargo lockfile against current advisories.
[group('requires Cargo workspace')]
audit:
    cargo audit --file Cargo.lock

# Check advisories, dependency bans, licenses, and sources.
[group('requires Cargo workspace')]
dependency-check:
    cargo deny --locked check

# Emit the locked Rust dependency license inventory as JSON.
[group('release evidence')]
license-inventory:
    cargo deny --locked list --format json --layout crate

# Write native-target CycloneDX JSON inventories beside the executable crate manifest.
[group('release evidence')]
sbom:
    cargo cyclonedx --format json --spec-version 1.6 --describe binaries --target x86_64-pc-windows-msvc --target-in-filename
    cargo cyclonedx --format json --spec-version 1.6 --describe binaries --target x86_64-unknown-linux-gnu --target-in-filename

# Run registered Cargo benchmark targets.
[group('requires benchmark targets')]
bench:
    cargo bench --workspace --locked
