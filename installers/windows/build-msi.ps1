#requires -Version 7.5
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

# Native 64-bit Windows Installer database with transactional service setup.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Payload,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
$files = @(Get-ChildItem -LiteralPath $Payload -File | Sort-Object Name)
if (!(Test-Path -LiteralPath (Join-Path $Payload 'rustyhistorian.exe')) -or
    (Test-Path -LiteralPath $Output)) { throw 'Need a built payload and a new MSI path.' }
$destination = [IO.Path]::GetFullPath($Output)
$work = (New-Item -ItemType Directory -Path ([IO.Path]::GetFullPath($Payload) + '.work')).FullName
$ddf = @('.Set Cabinet=on','.Set Compress=on','.Set CompressionType=MSZIP',
    '.Set CabinetNameTemplate=payload.cab','.Set DiskDirectoryTemplate=.','.Set MaxDiskSize=0')
for ($i=0; $i -lt $files.Count; $i++) {
    $file = $files[$i]
    if ($file.Name -notmatch '^[A-Za-z0-9._-]{1,100}$' -or $file.FullName -match '[^\x20-\x7e]|%') {
        throw 'Use an ASCII staging location and portable filenames.'
    }
    $ddf += '"{0}" f{1}' -f $file.FullName,$i
}
Push-Location -LiteralPath $work
try {
    Set-Content -LiteralPath payload.ddf -Value $ddf -Encoding ascii
    & "$env:SystemRoot\System32\makecab.exe" /V0 /F payload.ddf | Out-Null
    if ($LASTEXITCODE) { throw 'Cabinet creation failed.' }
} finally { Pop-Location }

function Invoke-InstallerMethod($Instance,[string]$Method,[object[]]$Arguments=@()) {
    $Instance.GetType().InvokeMember($Method,'InvokeMethod',$null,$Instance,$Arguments)
}
function Set-InstallerProperty($Instance,[string]$Name,[int]$Index,$Value) {
    $Instance.GetType().InvokeMember($Name,'SetProperty',$null,$Instance,@($Index,$Value))
}
$engine = New-Object -ComObject WindowsInstaller.Installer
$db = Invoke-InstallerMethod $engine OpenDatabase @($destination,3)
function Invoke-InstallerSql([string]$Query,$Parameters=$null) {
    try {
        $view = Invoke-InstallerMethod $db OpenView @($Query.Replace('~',[char]96))
        if ($Parameters) { Invoke-InstallerMethod $view Execute @($Parameters) }
        else { Invoke-InstallerMethod $view Execute }
        Invoke-InstallerMethod $view Close
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
    } catch { throw "Windows Installer rejected $Query. $_" }
}
function New-InstallerTable([string]$Name,[string]$Columns,[string]$Keys) {
    Invoke-InstallerSql "CREATE TABLE ~$Name~ ($Columns PRIMARY KEY $Keys)"
}
function Add-InstallerRow([string]$Name,[string]$Columns,[string]$Values) {
    $names = '~'+$Columns.Replace(',','~,~')+'~'
    Invoke-InstallerSql "INSERT INTO ~$Name~ ($names) VALUES ($Values)"
}
$info = $db.GetType().InvokeMember('SummaryInformation','GetProperty',$null,$db,@(15))
$fields = @{1=[int16]1252;2='Installation Database';3='RustyHistorian 1.0.0-rc.2';4='Dimitrios Zografos';
    7='x64;1033';9=[guid]::NewGuid().ToString('B').ToUpperInvariant();14=500;15=2;18='RustyHistorian packaging'}
foreach ($id in $fields.Keys) { Set-InstallerProperty $info Property $id $fields[$id] }
Invoke-InstallerMethod $info Persist

New-InstallerTable Property '~Property~ CHAR(72) NOT NULL, ~Value~ CHAR(0) NOT NULL LOCALIZABLE' '~Property~'
$properties = @{ ProductCode='{6D68B957-AE0B-4955-B1B3-B0859250C130}';ProductVersion='0.99.2';
    UpgradeCode='{191977E1-FCEB-49E7-B358-4466107E9101}';ProductLanguage='1033';ALLUSERS='1';
    ProductName='RustyHistorian 1.0.0-rc.2';Manufacturer='Dimitrios Zografos';ARPNOMODIFY='1';
    SecureCustomProperties='INSTALLDIR;DATADIR;RHPORT;RHOWNER;DESKTOP;PREVIOUS;NEWER'
    RHPORT='8086'; ARPPRODUCTICON='mark.ico'; DefaultUIFont='Normal' }
foreach ($key in $properties.Keys) { Add-InstallerRow Property 'Property,Value' "'$key','$($properties[$key])'" }
New-InstallerTable Directory '~Directory~ CHAR(72) NOT NULL, ~Directory_Parent~ CHAR(72), ~DefaultDir~ CHAR(255) NOT NULL LOCALIZABLE' '~Directory~'
Add-InstallerRow Directory 'Directory,DefaultDir' "'TARGETDIR','SourceDir'"
Add-InstallerRow Directory 'Directory,Directory_Parent,DefaultDir' "'ProgramFiles64Folder','TARGETDIR','.'"
Add-InstallerRow Directory 'Directory,Directory_Parent,DefaultDir' "'INSTALLDIR','ProgramFiles64Folder','RUSTYH~1|RustyHistorian'"
New-InstallerTable Feature '~Feature~ CHAR(38) NOT NULL, ~Feature_Parent~ CHAR(38), ~Title~ CHAR(64) LOCALIZABLE, ~Description~ CHAR(255) LOCALIZABLE, ~Display~ SHORT, ~Level~ SHORT NOT NULL, ~Directory_~ CHAR(72), ~Attributes~ SHORT NOT NULL' '~Feature~'
Add-InstallerRow Feature 'Feature,Title,Display,Level,Directory_,Attributes' "'Core','RustyHistorian',1,1,'INSTALLDIR',0"
New-InstallerTable Component '~Component~ CHAR(72) NOT NULL, ~ComponentId~ CHAR(38), ~Directory_~ CHAR(72) NOT NULL, ~Attributes~ SHORT NOT NULL, ~Condition~ CHAR(255), ~KeyPath~ CHAR(72)' '~Component~'
New-InstallerTable FeatureComponents '~Feature_~ CHAR(38) NOT NULL, ~Component_~ CHAR(72) NOT NULL' '~Feature_~,~Component_~'
New-InstallerTable File '~File~ CHAR(72) NOT NULL, ~Component_~ CHAR(72) NOT NULL, ~FileName~ CHAR(255) NOT NULL LOCALIZABLE, ~FileSize~ LONG NOT NULL, ~Version~ CHAR(72), ~Language~ CHAR(20), ~Attributes~ SHORT, ~Sequence~ SHORT NOT NULL' '~File~'
for ($i=0; $i -lt $files.Count; $i++) {
    $file = $files[$i]
    $key = [Text.Encoding]::UTF8.GetBytes('Tenqava/RustyHistorian/x64/'+$file.Name)
    $id = [guid]::new([byte[]]([Security.Cryptography.SHA256]::HashData($key)[0..15])).ToString('B').ToUpperInvariant()
    $display = $file.Name
    if ($display -notmatch '^[a-zA-Z0-9_-]{1,8}(\.[a-zA-Z0-9]{1,3})?$') {
        $display = ('RH{0:D6}{1}|{2}' -f $i,$file.Extension.Substring(0,[Math]::Min(4,$file.Extension.Length)),$file.Name)
    }
    Add-InstallerRow Component 'Component,ComponentId,Directory_,Attributes,KeyPath' "'c$i','$id','INSTALLDIR',256,'f$i'"
    Add-InstallerRow FeatureComponents 'Feature_,Component_' "'Core','c$i'"
    Add-InstallerRow File 'File,Component_,FileName,FileSize,Attributes,Sequence' "'f$i','c$i','$display',$($file.Length),16384,$($i+1)"
}
New-InstallerTable Media '~DiskId~ SHORT NOT NULL, ~LastSequence~ SHORT NOT NULL, ~DiskPrompt~ CHAR(64) LOCALIZABLE, ~Cabinet~ CHAR(255), ~VolumeLabel~ CHAR(32), ~Source~ CHAR(72)' '~DiskId~'
Add-InstallerRow Media 'DiskId,LastSequence,Cabinet' "1,$($files.Count),'#payload.cab'"
$record = Invoke-InstallerMethod $engine CreateRecord @(1)
Invoke-InstallerMethod $record SetStream @(1,"$work\payload.cab")
Invoke-InstallerSql "INSERT INTO ~_Streams~ (~Name~,~Data~) VALUES ('payload.cab',?)" $record
New-InstallerTable InstallExecuteSequence '~Action~ CHAR(72) NOT NULL, ~Condition~ CHAR(255), ~Sequence~ SHORT' '~Action~'
$actions = [ordered]@{ CostInitialize=800; FileCost=900; CostFinalize=1000; InstallValidate=1400;
    InstallInitialize=1500; ProcessComponents=1600; UnpublishFeatures=1800; RemoveShortcuts=3200; RemoveRegistryValues=2600; RemoveFiles=3500;
    InstallFiles=4000; CreateShortcuts=4500; WriteRegistryValues=5000; RegisterUser=6000; RegisterProduct=6100; PublishFeatures=6300;
    PublishProduct=6400; InstallFinalize=6600 }
foreach ($action in $actions.Keys) { Add-InstallerRow InstallExecuteSequence 'Action,Sequence' "'$action',$($actions[$action])" }
. "$PSScriptRoot/setup-tables.ps1"
Invoke-InstallerMethod $db Commit
foreach ($handle in @($record,$info,$db)) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($handle) }

# Read back the committed stream, extract in our own empty directory and compare each file.
$readDb = Invoke-InstallerMethod $engine OpenDatabase @($destination,0)
$readInfo = $engine.GetType().InvokeMember('SummaryInformation','GetProperty',$null,$engine,@($destination,0))
if ($readInfo.GetType().InvokeMember('Property','GetProperty',$null,$readInfo,@(4)) -cne 'Dimitrios Zografos') {
    throw 'MSI author mismatch.'
}
$propsView = Invoke-InstallerMethod $readDb OpenView @('SELECT ~Property~,~Value~ FROM ~Property~'.Replace('~',[char]96))
Invoke-InstallerMethod $propsView Execute
$actual = @{}
while ($row = Invoke-InstallerMethod $propsView Fetch) {
    $name = $row.GetType().InvokeMember('StringData','GetProperty',$null,$row,@(1))
    $actual[$name] = $row.GetType().InvokeMember('StringData','GetProperty',$null,$row,@(2))
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($row)
}
Invoke-InstallerMethod $propsView Close
if ($actual.Manufacturer -cne 'Dimitrios Zografos' -or $actual.ProductVersion -cne '0.99.2' -or
    $actual.ProductName -cne 'RustyHistorian 1.0.0-rc.2') { throw 'MSI product identity mismatch.' }
foreach ($handle in @($readInfo,$propsView)) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($handle) }
$view = Invoke-InstallerMethod $readDb OpenView @("SELECT ~Data~ FROM ~_Streams~ WHERE ~Name~='payload.cab'".Replace('~',[char]96))
Invoke-InstallerMethod $view Execute
$embedded = Invoke-InstallerMethod $view Fetch
$size = $embedded.GetType().InvokeMember('DataSize','GetProperty',$null,$embedded,@(1))
if ($size -ne (Get-Item -LiteralPath "$work\payload.cab").Length) { throw 'Embedded cabinet length mismatch.' }
$stream = [IO.File]::Open("$work\embedded.cab",[IO.FileMode]::CreateNew)
try {
    while ($stream.Length -lt $size) {
        $chunk = Invoke-InstallerMethod $embedded ReadStream @(1,[int][Math]::Min(65536,$size-$stream.Length),1)
        if (!$chunk.Length) { throw 'Truncated MSI cabinet.' }
        $bytes = [Text.Encoding]::Latin1.GetBytes($chunk)
        $stream.Write($bytes,0,$bytes.Length)
    }
} finally { $stream.Dispose() }
if ((Get-FileHash "$work\embedded.cab").Hash -ne (Get-FileHash "$work\payload.cab").Hash) {
    throw 'Embedded cabinet hash mismatch.'
}
$check = New-Item -ItemType Directory -Path "$work\expanded"
& "$env:SystemRoot\System32\expand.exe" "$work\embedded.cab" '-F:*' $check.FullName | Out-Null
if ($LASTEXITCODE) { throw 'Cabinet extraction failed.' }
for ($i=0; $i -lt $files.Count; $i++) {
    if ((Get-FileHash -LiteralPath "$check\f$i").Hash -ne (Get-FileHash -LiteralPath $files[$i].FullName).Hash) {
        throw 'Cabinet payload mismatch.'
    }
}
Write-Output "Verified embedded MSI cabinet and $($files.Count) extracted files."
