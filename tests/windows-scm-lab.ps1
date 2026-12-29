#requires -Version 7.5
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string] $Binary,
    [string] $OpenSsl = 'openssl.exe'
)

$ErrorActionPreference = 'Stop'
$serviceName = 'RustyHistorian'
$identity = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'The SCM lab requires an elevated PowerShell session on an isolated Windows host.'
}
if (Get-Service -Name $serviceName -ErrorAction SilentlyContinue) {
    throw 'The SCM lab requires an unused RustyHistorian service name.'
}

$sourceBinary = (Resolve-Path -LiteralPath $Binary).Path
$node = (Get-Command node.exe -CommandType Application).Source
$opensslPath = (Get-Command $OpenSsl -CommandType Application).Source
$sc = Join-Path $env:SystemRoot 'System32\sc.exe'
$icacls = Join-Path $env:SystemRoot 'System32\icacls.exe'
$fixture = Join-Path $PSScriptRoot 'scm-fixture.mjs'
$lab = Join-Path $env:ProgramData ('RustyHistorian-scm-lab-' + [Guid]::NewGuid().ToString('N'))

function Invoke-ScmLabCommand {
    param([string] $Executable, [string[]] $ArgumentList)
    $startup = [Diagnostics.ProcessStartInfo]::new($Executable)
    $startup.UseShellExecute = $false
    $startup.CreateNoWindow = $true
    foreach ($argument in $ArgumentList) {
        $startup.ArgumentList.Add($argument)
    }
    $command = [Diagnostics.Process]::Start($startup)
    try {
        if (-not $command.WaitForExit(120000)) {
            $command.Kill()
            throw "$Executable reached its laboratory deadline."
        }
        if ($command.ExitCode -ne 0) {
            throw "$Executable returned exit code $($command.ExitCode)."
        }
    } finally {
        $command.Dispose()
    }
}

function Get-ScmLabRegistration {
    Get-CimInstance Win32_Service -Filter "Name='$serviceName'"
}

function Wait-ScmLabProcess {
    param([uint32] $PreviousProcess = 0)
    $deadline = [Diagnostics.Stopwatch]::StartNew()
    while ($deadline.Elapsed.TotalSeconds -lt 45) {
        $registration = Get-ScmLabRegistration
        if ($registration.ProcessId -gt 0 -and $registration.ProcessId -ne $PreviousProcess -and $registration.State -eq 'Running') {
            return $registration
        }
        Start-Sleep -Milliseconds 250
    }
    throw 'SCM did not report the expected running process.'
}

$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
try {
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
} finally {
    $listener.Stop()
}

$registered = $false
New-Item -Path $lab -ItemType Directory | Out-Null
Write-Output "Synthetic evidence directory $lab"
try {
    Invoke-ScmLabCommand $icacls @(
        $lab, '/inheritance:r', '/grant:r', '*S-1-5-32-544:(OI)(CI)F', '*S-1-5-18:(OI)(CI)F', '*S-1-5-19:RX'
    )
    $installedBinary = Join-Path $lab 'rustyhistorian.exe'
    Copy-Item -LiteralPath $sourceBinary -Destination $installedBinary
    Invoke-ScmLabCommand $node @($fixture, 'prepare', $lab, $port, $installedBinary, $opensslPath)
    $state = Join-Path $lab 'state'
    $config = Join-Path $lab 'server.json'
    foreach ($file in @($installedBinary, $config, (Join-Path $lab 'server.pem'), (Join-Path $lab 'server.key'), (Join-Path $lab 'ca.pem'))) {
        Invoke-ScmLabCommand $icacls @($file, '/grant:r', '*S-1-5-19:RX')
    }
    Invoke-ScmLabCommand $icacls @($state, '/grant:r', '*S-1-5-19:(OI)(CI)M', '/T')

    $serviceCommand = '"{0}" windows-service "{1}" "{2}"' -f $installedBinary, $state, $config
    Invoke-ScmLabCommand $sc @('create', $serviceName, 'binPath=', $serviceCommand, 'start=', 'auto', 'obj=', 'NT AUTHORITY\LocalService')
    $registered = $true
    Invoke-ScmLabCommand $sc @('failure', $serviceName, 'reset=', '60', 'actions=', 'restart/1000')
    Start-Service -Name $serviceName
    $first = Wait-ScmLabProcess
    if ($first.StartMode -ne 'Auto' -or ($first.StartName -notmatch '(^|\\)LocalService$')) {
        throw 'Unexpected SCM startup or account configuration.'
    }
    Invoke-ScmLabCommand $node @($fixture, 'write', $lab, $port)

    $ownedProcess = Get-Process -Id $first.ProcessId
    if ($ownedProcess.Path -ne $installedBinary) {
        throw 'SCM service process image does not match the synthetic lab executable.'
    }
    Stop-Process -InputObject $ownedProcess -Force
    $second = Wait-ScmLabProcess -PreviousProcess $first.ProcessId
    Invoke-ScmLabCommand $node @($fixture, 'verify', $lab, $port)

    Stop-Service -Name $serviceName
    (Get-Service -Name $serviceName).WaitForStatus('Stopped', [TimeSpan]::FromSeconds(30))
    Invoke-ScmLabCommand $node @($fixture, 'reopen', $lab, $port, $installedBinary)
    [ordered]@{
        os = [Environment]::OSVersion.VersionString
        binary_sha256 = (Get-FileHash -LiteralPath $installedBinary).Hash.ToLowerInvariant()
        start_mode = $first.StartMode
        account = $first.StartName
        original_pid = $first.ProcessId
        restarted_pid = $second.ProcessId
        initial_backend = (Get-Content -LiteralPath (Join-Path $lab 'write-status.json') -Raw | ConvertFrom-Json).storage.backend
        recovered_backend = (Get-Content -LiteralPath (Join-Path $lab 'verify-status.json') -Raw | ConvertFrom-Json).storage.backend
        verified = $true
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $lab 'scm-result.json')
} finally {
    try {
        if ($registered) {
            try {
                Stop-Service -Name $serviceName
                (Get-Service -Name $serviceName).WaitForStatus('Stopped', [TimeSpan]::FromSeconds(30))
            } finally {
                Invoke-ScmLabCommand $sc @('delete', $serviceName)
            }
        }
    } finally {
        foreach ($key in @('ca.key', 'server.key', 'collector.key', 'reader.key', 'operator.key')) {
            $keyPath = Join-Path $lab $key
            if (Test-Path -LiteralPath $keyPath -PathType Leaf) {
                Remove-Item -LiteralPath $keyPath
            }
        }
    }
}
