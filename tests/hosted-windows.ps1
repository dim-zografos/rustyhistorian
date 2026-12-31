#requires -Version 7.5
#requires -RunAsAdministrator
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'dim-zografos/rustyhistorian' -or $env:GITHUB_ACTOR -cne 'dim-zografos' -or
    $env:GITHUB_TRIGGERING_ACTOR -cne $env:GITHUB_ACTOR -or
    ($env:GITHUB_REF -cne 'refs/heads/main' -and
      ($env:GITHUB_REF -cne 'refs/tags/v1.0.0-rc.2' -or $env:GITHUB_REF_PROTECTED -cne 'true')) -or
    $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch') {throw 'Requires an isolated hosted runner'}
$os = Get-CimInstance Win32_OperatingSystem
if ($os.Caption -notmatch 'Windows Server (2022|2025)') {throw 'Unexpected Windows target'}
Write-Output "$($os.Caption) $($os.Version)"
$msi = (Resolve-Path -LiteralPath 'bundle/rustyhistorian-1.0.0-rc.2-windows-x86_64.msi').Path
$homeDir = Join-Path $env:ProgramFiles 'RustyHistorian'
$exe = Join-Path $homeDir 'rustyhistorian.exe'
$manager = Join-Path $homeDir 'Service.ps1'
$name = 'RustyHistorian'
if ((Test-Path -LiteralPath $homeDir) -or (Get-Service -Name $name -ErrorAction SilentlyContinue) -or
    (Test-Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6D68B957-AE0B-4955-B1B3-B0859250C130}')) {
    throw 'Require a fresh runner'
}
$lab = Join-Path $env:ProgramData ('RustyHistorian-test-' + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $lab)
function Set-LabAccess([string]$Path, [string[]]$Rules) {
    & "$env:SystemRoot\System32\icacls.exe" $Path @Rules
    if ($LASTEXITCODE) {throw 'Cannot grant the required access'}
}
Set-LabAccess $lab @('/inheritance:r','/grant:r','*S-1-5-32-544:(OI)(CI)F','*S-1-5-18:(OI)(CI)F','*S-1-5-19:RX')
$upgrade=$os.Caption -match '2025'
$root=Join-Path $env:ProgramData RustyHistorian
$pathKey='HKLM:\SOFTWARE\RustyHistorian\Setup'
if((Test-Path $root) -or (Test-Path $pathKey) -or $env:GITHUB_REF_PROTECTED -ne 'true'){throw 'Require empty protected lab'}
$payload=Join-Path $env:ProgramFiles RustyHistorian
$data=Join-Path $root data
$options=@('DESKTOP=1')
if($upgrade) {
    $payload=Join-Path $env:ProgramFiles 'RustyHistorian Pilot'
    $volume=if((Get-PSDrive D -ErrorAction SilentlyContinue).Free -ge 10GB){'D:'}else{'C:'}
    $data="$volume\RustyHistorianPilot\data"
    if(Test-Path (Split-Path $data)){throw 'Non-empty data destination'}
    $options+=@(('INSTALLDIR="'+$payload+'"'),('DATADIR="'+$data+'"'))
    Write-Output "Alternate data volume $volume"
}
$server=Join-Path $payload 'rustyhistorian.exe'
$admin=Join-Path $payload 'rustyhistorian-admin.exe'
$profile=Join-Path $root 'access\admin.json'
function Invoke-LabInstaller($Operation,$Package,$Arguments=@(),[switch]$ExpectFailure) {
    $log = Join-Path $lab ("$Operation-"+[guid]::NewGuid().ToString('N')+'.log')
    $params=@("/$Operation", ('"'+$Package+'"'), '/qn','/norestart','/L*v',('"'+$log+'"'))+$Arguments
    $process=Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -WindowStyle Hidden -Wait -PassThru -ArgumentList $params
    if($ExpectFailure){
        if($process.ExitCode -ne 1603){throw "Unexpected negative MSI result $($process.ExitCode)"}
        return
    }
    if ($process.ExitCode) {
        Select-String -LiteralPath $log -Pattern 'Error [0-9]{4}|Return value 3|CustomAction RH\w+ returned' | Select-Object -Last 8
        Get-ItemPropertyValue $pathKey LastFailure -ErrorAction SilentlyContinue
        throw "Windows Installer /$Operation returned $($process.ExitCode)"
    }
}
function Test-Deployment {
    $registration=Get-CimInstance Win32_Service -Filter "Name='$name'"
    if ($registration.StartName -ne 'NT AUTHORITY\LocalService' -or $registration.StartMode -ne 'Auto' -or
        $registration.State -ne 'Running' -or (Get-Process -Id $registration.ProcessId).Path -ne $server) {
        throw 'Unexpected SCM registration'
    }
    if((Get-ItemPropertyValue $pathKey User) -ne [Security.Principal.WindowsIdentity]::GetCurrent().User.Value){throw 'Wrong user'}
    if((Get-ItemPropertyValue $pathKey Data) -ne $data){throw 'Wrong store'}
    foreach($file in 'rustyhistorian.exe','rustyhistorian-admin.exe','Service.ps1') {
        if((Get-FileHash (Join-Path $payload $file)).Hash -ne (Get-FileHash (Join-Path 'bundle' $file)).Hash){throw 'Wrong payload'}
    }
    foreach($location in 'CommonPrograms','CommonDesktopDirectory'){
        $shortcut=Join-Path ([Environment]::GetFolderPath($location)) 'RustyHistorian Administration.lnk'
        if(!(Test-Path -LiteralPath $shortcut)){throw "Missing shortcut $location"}
    }
    $probe=Start-Process $admin -ArgumentList ('--probe "'+$profile+'"') -WindowStyle Hidden -Wait -PassThru
    if($probe.ExitCode){throw 'Installed native profile failed'}
}
if ($upgrade) {
    $previous=Join-Path $lab 'rc1.msi'
    Invoke-WebRequest 'https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.1/rustyhistorian-1.0.0-rc.1-windows-x86_64.msi' -OutFile $previous
    if((Get-FileHash $previous).Hash -ne '85ee9332ea1938b016c8003e963f0a9a25c89e5149200f59a6c88d7909af43be'){throw 'Wrong RC1'}
    Invoke-LabInstaller i $previous
    $before=(Get-FileHash $exe).Hash
    Invoke-LabInstaller i $msi @('DATADIR=invalid') -ExpectFailure
    if((Get-FileHash $exe).Hash -ne $before){throw 'Failed upgrade lost the previous payload'}
}
Invoke-LabInstaller i $msi $options
Test-Deployment
$key=(Get-FileHash "$root\access\operator.key").Hash
node tests/installed-process.mjs $root seed
if ($LASTEXITCODE) {throw 'Mixed ingestion failed'}
Restart-Service $name
Test-Deployment
node tests/installed-process.mjs $root restart
if ($LASTEXITCODE) {throw 'Restart reconciliation failed'}
Invoke-LabInstaller fa $msi $options
Test-Deployment
if((Get-FileHash "$root\access\operator.key").Hash -ne $key){throw 'Repair rotated credentials'}
Stop-Service $name
$restored=Join-Path $lab 'recovered'
& $server restore "$root\backups\backup-process" $restored
if ($LASTEXITCODE){throw 'Restore failed'}
Set-LabAccess $restored @('/grant:r','NT SERVICE\RustyHistorian:(OI)(CI)M','/T')
# Point only the disposable SCM registration at the independent copy. Restore its exact path before removal.
$original=(Get-CimInstance Win32_Service -Filter "Name='$name'").PathName
$alternate=$original.Replace($data,$restored)
if ($alternate -eq $original){throw 'Cannot select restored store'}
try {
    & sc.exe config $name binPath= $alternate
    if ($LASTEXITCODE){throw 'Cannot test restore'}
    Start-Service $name
    node tests/installed-process.mjs $root restore
    if ($LASTEXITCODE){throw 'Restored history mismatch'}
} finally {
    Stop-Service $name
    & sc.exe config $name binPath= $original
    if ($LASTEXITCODE){throw 'Cannot restore test configuration'}
}
Start-Service $name
foreach($pass in 1,2){
    Invoke-LabInstaller x $msi
    if((Test-Path $server) -or (Test-Path $admin) -or (Get-Service $name -ErrorAction SilentlyContinue)){throw 'Uninstall incomplete'}
    foreach ($item in "$data\wal\commits.rhi","$root\backups\backup-process","$root\config\server.key",$profile) {
        if(!(Test-Path -LiteralPath $item)){throw 'Uninstall removed protected state'}
    }
    if($pass -eq 1){
        Invoke-LabInstaller i $msi $options
        Test-Deployment
        if((Get-FileHash "$root\access\operator.key").Hash -ne $key){throw 'Reinstall rotated credentials'}
        node tests/installed-process.mjs $root restore
        if ($LASTEXITCODE){throw 'Reinstallation lost history'}
    }
}
Write-Output 'MSI, installed SCM, native probe, restart, backup restore, repair, reinstall and removal verified.'
