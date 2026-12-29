#requires -Version 7.5
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

# Run in a fresh PowerShell session in the checkout root, before cargo build.
$ErrorActionPreference = 'Stop'
if ($env:CARGO_ENCODED_RUSTFLAGS -or $env:RUSTFLAGS -or ($IsWindows -and $env:CFLAGS_x86_64_pc_windows_msvc)) {
    throw 'Use an isolated release shell without inherited build overrides.'
}
$mapping = [ordered]@{}
$mapping[$HOME] = 'build-home'
$mapping[(Get-Location).Path] = 'rustyhistorian'
if ($env:CARGO_HOME) { $mapping[(Resolve-Path -LiteralPath $env:CARGO_HOME).Path] = 'cargo' }
$prefixes = foreach ($path in $mapping.Keys) {
    if ($path -match '[=\x00-\x1f]') { throw 'Unsupported build path.' }
    "--remap-path-prefix=$path=$($mapping[$path])"
    if ($IsWindows) { "--remap-path-prefix=$($path.Replace('\','/'))=$($mapping[$path])" }
}
if ($IsWindows) {
    # cc passes CFLAGS as whitespace-separated options. Use one map per
    # independent root. An ancestor already covers the full native subtree.
    $maps = foreach ($path in $mapping.Keys) {
        $covered = $mapping.Keys | Where-Object { $path.StartsWith($_ + '\', [StringComparison]::OrdinalIgnoreCase) }
        if (!$covered) {
            if ($path -match '\s') { throw 'Use a build root without spaces for MSVC path mapping.' }
            "/pathmap:$path=$($mapping[$path])"
        }
    }
    $env:CFLAGS_x86_64_pc_windows_msvc = '/experimental:deterministic ' + ($maps -join ' ')
}
$env:CARGO_ENCODED_RUSTFLAGS = $prefixes -join [char]31
$env:CARGO_INCREMENTAL = '0'
