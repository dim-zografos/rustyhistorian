#requires -Version 7.5
#requires -RunAsAdministrator
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'dim-zografos/rustyhistorian' -or $env:GITHUB_ACTOR -cne 'dim-zografos' -or
    $env:GITHUB_TRIGGERING_ACTOR -cne $env:GITHUB_ACTOR -or
    ($env:GITHUB_REF -cne 'refs/heads/main' -and
      ($env:GITHUB_REF -cne 'refs/tags/v1.0.0-rc.1' -or $env:GITHUB_REF_PROTECTED -cne 'true')) -or
    $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch') {throw 'Requires an isolated hosted runner'}
$os = Get-CimInstance Win32_OperatingSystem
if ($os.Caption -notmatch 'Windows Server (2022|2025)') {throw 'Unexpected Windows target'}
Write-Output "$($os.Caption) $($os.Version)"
$msi = (Resolve-Path -LiteralPath 'bundle/rustyhistorian-1.0.0-rc.1-windows-x86_64.msi').Path
$homeDir = Join-Path $env:ProgramFiles 'RustyHistorian'
$exe = Join-Path $homeDir 'rustyhistorian.exe'
$manager = Join-Path $homeDir 'Service.ps1'
$name = 'RustyHistorian'
if ((Test-Path -LiteralPath $homeDir) -or (Get-Service -Name $name -ErrorAction SilentlyContinue) -or
    (Test-Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{F3B232D0-CCAF-4EF5-BE66-81AEF50C9B42}')) {
    throw 'Require a fresh runner'
}
$lab = Join-Path $env:ProgramData ('RustyHistorian-test-' + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $lab)
function Set-LabAccess([string]$Path, [string[]]$Rules) {
    & "$env:SystemRoot\System32\icacls.exe" $Path @Rules
    if ($LASTEXITCODE) {throw 'Cannot grant the required access'}
}
Set-LabAccess $lab @('/inheritance:r','/grant:r','*S-1-5-32-544:(OI)(CI)F','*S-1-5-18:(OI)(CI)F','*S-1-5-19:RX')
function Invoke-LabInstaller([ValidateSet('i','x')]$Operation) {
    $log = Join-Path $lab "$Operation.log"
    $process = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -WindowStyle Hidden -Wait -PassThru -ArgumentList @(
        "/$Operation", ('"'+$msi+'"'), '/qn','/norestart','/L*v',('"'+$log+'"'))
    if ($process.ExitCode) {
        Select-String -LiteralPath $log -Pattern 'Error [0-9]{4}|Return value 3' | Select-Object -Last 4
        throw "Windows Installer /$Operation returned $($process.ExitCode)"
    }
}
function Test-LabPhase([string]$Phase) {
    $registration = Get-CimInstance Win32_Service -Filter "Name='$name'"
    if ($registration.StartName -ne 'NT AUTHORITY\LocalService' -or $registration.StartMode -ne 'Auto' -or
        $registration.State -ne 'Running' -or (Get-Process -Id $registration.ProcessId).Path -ne $exe) {
        throw 'Unexpected SCM registration'
    }
    node tests/installed-client.mjs $Phase $lab $port
    if ($LASTEXITCODE) {throw "Client failed during $Phase"}
}
Invoke-LabInstaller i
if (Get-Service -Name $name -ErrorAction SilentlyContinue) {throw 'Installation created an unprovisioned service'}
foreach ($file in @('rustyhistorian.exe','Service.ps1')) {
    if ((Get-FileHash -LiteralPath (Join-Path $homeDir $file)).Hash -ne
        (Get-FileHash -LiteralPath (Join-Path 'bundle' $file)).Hash) {throw 'Installed content mismatch'}
}
$port = node tests/hosted-fixture.mjs $exe $lab
if ($LASTEXITCODE -or "$port" -notmatch '^[1-9]\d{0,4}$') {throw 'Setup failed'}
$state = Join-Path $lab 'state'
$config = Join-Path $lab 'server.json'
foreach ($file in @('server.json','server.pem','server.key','ca.pem')) {
    Set-LabAccess (Join-Path $lab $file) @('/grant:r','*S-1-5-19:R')
}
Set-LabAccess (Join-Path $lab 'backups') @('/grant:r','*S-1-5-19:(OI)(CI)M')
foreach ($phase in @('seed','restore')) {
    if ($phase -eq 'restore') {
        $state = Join-Path $lab 'restored'
        & $exe restore (Join-Path $lab 'backups\backup-installed') $state
        if ($LASTEXITCODE) {throw 'Offline restore failed'}
    }
    Set-LabAccess $state @('/grant:r','*S-1-5-19:(OI)(CI)M','/T')
    & $manager -Action Register -Config $config -DataDirectory $state
    try {
        Start-Service -Name $name
        Test-LabPhase $phase
        if ($phase -eq 'seed') {
            Restart-Service -Name $name
            Test-LabPhase 'restart'
        }
    } finally {
        & $manager -Action Remove -Config $config -DataDirectory $state
    }
}
Invoke-LabInstaller x
if ((Test-Path -LiteralPath $exe) -or (Get-Service -Name $name -ErrorAction SilentlyContinue)) {throw 'Uninstall incomplete'}
foreach ($item in @('state\wal\commits.rhi','restored\wal\commits.rhi','server.json','server.key','backups\backup-installed')) {
    if (!(Test-Path -LiteralPath (Join-Path $lab $item))) {throw 'Uninstall removed protected state'}
}
Write-Output 'MSI, installed SCM, restart, backup restore and uninstall verified.'
