#requires -Version 7.5
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

#requires -RunAsAdministrator
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Register','Remove')][string]$Action,
    [string]$DataDirectory = "$env:ProgramData\RustyHistorian\data",
    [string]$Config = "$env:ProgramData\RustyHistorian\config\server.json",
    [ValidateSet('Auto','Demand')][string]$Startup = 'Auto'
)
$ErrorActionPreference = 'Stop'
$name = 'RustyHistorian'
$sc = Join-Path $env:SystemRoot 'System32\sc.exe'
$binary = Join-Path $PSScriptRoot 'rustyhistorian.exe'
function Invoke-HistorianControl([string[]]$Arguments) {
    & $sc @Arguments
    if ($LASTEXITCODE) { throw "SCM operation failed ($LASTEXITCODE). Inspect sc.exe qc $name." }
}
foreach ($path in @($binary,$DataDirectory,$Config)) {
    if ($path -notmatch '^[A-Za-z]:\\' -or $path -match '["%\r\n]' -or $path.EndsWith('\') -or
        [IO.Path]::GetFullPath($path) -cne $path) {
        throw 'Use canonical absolute local paths without quotes or environment variables.'
    }
}
$commandLine = '"{0}" windows-service "{1}" "{2}"' -f $binary,$DataDirectory,$Config
$current = Get-CimInstance Win32_Service -Filter "Name='$name'"
if ($Action -eq 'Remove') {
    if (!$current -or $current.PathName -cne $commandLine -or $current.StartName -ne 'NT AUTHORITY\LocalService') {
        throw 'Registration does not match these exact paths and service identity.'
    }
    Stop-Service -Name $name
    (Get-Service -Name $name).WaitForStatus('Stopped',[TimeSpan]::FromSeconds(60))
    Invoke-HistorianControl @('delete',$name)
    return
}
if ($current) { throw 'Service name already registered. Verify and remove the previous registration first.' }
if (!(Test-Path -LiteralPath $DataDirectory -PathType Container) -or
    !(Test-Path -LiteralPath $Config -PathType Leaf)) { throw 'Provision state and server.json first.' }
& $binary check-config $Config
if ($LASTEXITCODE) { throw 'Configuration rejected.' }
Invoke-HistorianControl @('create',$name,'binPath=',$commandLine,'start=','disabled','obj=','NT AUTHORITY\LocalService')
Invoke-HistorianControl @('sidtype',$name,'unrestricted')
Invoke-HistorianControl @('description',$name,'RustyHistorian industrial history service')
Invoke-HistorianControl @('failure',$name,'reset=','86400','actions=','restart/5000/restart/30000/restart/300000')
Invoke-HistorianControl @('config',$name,'start=',$Startup.ToLowerInvariant())
Write-Output 'Registered but stopped. Check the service SID permissions before Start-Service RustyHistorian.'
