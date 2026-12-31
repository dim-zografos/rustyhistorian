#requires -Version 7.5
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

[CmdletBinding()]
param([string]$Binary='target/release/rustyhistorian.exe',[string]$Admin='desktop/target/release/rustyhistorian-admin.exe',[string]$Directory='dist/windows')
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') { throw 'Build on x64 Windows.' }
$out = (New-Item -ItemType Directory -Path $Directory).FullName
$stage = (New-Item -ItemType Directory -Path ($out+'.stage')).FullName
$base = 'rustyhistorian-1.0.0-rc.2-windows-x86_64'
Copy-Item -LiteralPath $Admin -Destination "$stage\rustyhistorian-admin.exe"
Copy-Item -LiteralPath $Binary -Destination "$stage\rustyhistorian.exe"
Copy-Item -LiteralPath 'installers/windows/Service.ps1','LICENSE','CHANGELOG.md','docs/release/INSTALL.md','docs/openapi.json' -Destination $stage
node scripts/release-inventory.mjs $stage
if ($LASTEXITCODE) {throw 'Dependency inventory failed.'}
Copy-Item -Path "$stage\*" -Destination $out
$zip = "$out\$base.zip"
[IO.Compression.ZipFile]::CreateFromDirectory($stage,$zip)
$expanded = "$stage.zipcheck"
[IO.Compression.ZipFile]::ExtractToDirectory($zip,$expanded)
foreach ($file in Get-ChildItem -LiteralPath $stage -File) {
    $expected = (Get-FileHash -LiteralPath $file.FullName).Hash
    if ((Get-FileHash -LiteralPath (Join-Path $expanded $file.Name)).Hash -ne $expected) {
        throw 'ZIP validation failed.'
    }
}
$msi = "$out\$base.msi"
& "$PSScriptRoot\build-msi.ps1" -Payload $stage -Output $msi
# Only ship immediate files in the release directory, never staging or cabinet inputs.
$checksums = foreach ($file in Get-ChildItem -LiteralPath $out -File | Sort-Object Name) {
    (Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant() + '  ' + $file.Name
}
Set-Content -LiteralPath "$out\SHA256SUMS" -Value $checksums -Encoding ascii
Write-Output "Unsigned release candidate. Release files at $out"
