# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0
# Dot sourced by build-msi.ps1. Everything below runs at package build time.
$icon = (Resolve-Path "$PSScriptRoot/../../assets/brand/mark.ico").Path
$adminIndex = [array]::IndexOf($files.Name,'rustyhistorian-admin.exe')
if ($adminIndex -lt 0) {throw 'Native Administration missing'}
$serverHash = (Get-FileHash -LiteralPath (Join-Path $Payload 'rustyhistorian.exe')).Hash.ToLowerInvariant()
$adminHash = (Get-FileHash -LiteralPath $files[$adminIndex].FullName).Hash.ToLowerInvariant()
Set-Content "$work\Payload.cs" -Encoding ascii -Value ('static class Payload {public const string Admin="'+$adminHash+'", Server="'+$serverHash+'";}')
& "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /debug- /warnaserror `
    "/win32icon:$icon" "/out:$work\setup.exe" /reference:System.Web.Extensions.dll /reference:System.ServiceProcess.dll `
    "$PSScriptRoot\Setup.cs" "$PSScriptRoot\Lifecycle.cs" "$work\Payload.cs"
if ($LASTEXITCODE) {throw 'Bootstrap compilation failed'}
function Add-SetupStream($Table,$Name,$Path) {
    $streamRecord = Invoke-InstallerMethod $engine CreateRecord @(1)
    Invoke-InstallerMethod $streamRecord SetStream @(1,$Path)
    Invoke-InstallerSql "INSERT INTO ~$Table~ (~Name~,~Data~) VALUES ('$Name',?)" $streamRecord
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($streamRecord)
}
foreach($table in 'Binary','Icon'){
    New-InstallerTable $table '~Name~ CHAR(72) NOT NULL, ~Data~ OBJECT NOT NULL' '~Name~'
}
Add-SetupStream Binary Setup "$work\setup.exe"
Add-SetupStream Binary Mark $icon
Add-SetupStream Icon mark.ico $icon
New-InstallerTable Registry '~Registry~ CHAR(72) NOT NULL, ~Root~ SHORT NOT NULL, ~Key~ CHAR(255) NOT NULL LOCALIZABLE, ~Name~ CHAR(255) LOCALIZABLE, ~Value~ CHAR(0) LOCALIZABLE, ~Component_~ CHAR(72) NOT NULL' '~Registry~'
New-InstallerTable Shortcut '~Shortcut~ CHAR(72) NOT NULL, ~Directory_~ CHAR(72) NOT NULL, ~Name~ CHAR(128) NOT NULL LOCALIZABLE, ~Component_~ CHAR(72) NOT NULL, ~Target~ CHAR(72) NOT NULL, ~Arguments~ CHAR(255), ~Description~ CHAR(255) LOCALIZABLE, ~Hotkey~ SHORT, ~Icon_~ CHAR(72), ~IconIndex~ SHORT, ~ShowCmd~ SHORT, ~WkDir~ CHAR(72), ~DisplayResourceDLL~ CHAR(255), ~DisplayResourceId~ SHORT, ~DescriptionResourceDLL~ CHAR(255), ~DescriptionResourceId~ SHORT' '~Shortcut~'
Add-InstallerRow Component 'Component,ComponentId,Directory_,Attributes,Condition,KeyPath' "'Desk','{D8243735-C45C-49A7-A155-24E438B02628}','INSTALLDIR',260,'DESKTOP','DeskValue'"
Add-InstallerRow FeatureComponents 'Feature_,Component_' "'Core','Desk'"
Add-InstallerRow Registry 'Registry,Root,Key,Name,Value,Component_' "'DeskValue',2,'Software\RustyHistorian\Shortcuts','Desktop','#1','Desk'"
$profileArg = '--profile "[CommonAppDataFolder]RustyHistorian\access\admin.json"'
foreach($folder in 'ProgramMenuFolder','DesktopFolder','CommonAppDataFolder'){
    Add-InstallerRow Directory 'Directory,Directory_Parent,DefaultDir' "'$folder','TARGETDIR','.'"
    if($folder -eq 'CommonAppDataFolder'){continue}
    $component = if ($folder -eq 'DesktopFolder') {'Desk'} else {"c$adminIndex"}
    Add-InstallerRow Shortcut 'Shortcut,Directory_,Name,Component_,Target,Arguments,Icon_,WkDir' "'Link$folder','$folder','RHADMIN|RustyHistorian Administration','$component','[#f$adminIndex]','$profileArg','mark.ico','INSTALLDIR'"
}

New-InstallerTable Upgrade '~UpgradeCode~ CHAR(38) NOT NULL, ~VersionMin~ CHAR(20), ~VersionMax~ CHAR(20), ~Language~ CHAR(255), ~Attributes~ LONG NOT NULL, ~Remove~ CHAR(255), ~ActionProperty~ CHAR(72) NOT NULL' '~UpgradeCode~,~VersionMin~,~VersionMax~,~Language~,~Attributes~'
Add-InstallerRow Upgrade 'UpgradeCode,VersionMin,VersionMax,Attributes,ActionProperty' "'$($properties.UpgradeCode)','0.99.1','0.99.2',256,'PREVIOUS'"
Add-InstallerRow Upgrade 'UpgradeCode,VersionMin,Attributes,ActionProperty' "'$($properties.UpgradeCode)','0.99.2',2,'NEWER'"
# Restore the installed location on repair and uninstall. Probe runtime prerequisites before elevation.
New-InstallerTable AppSearch '~Property~ CHAR(72) NOT NULL, ~Signature_~ CHAR(72) NOT NULL' '~Property~,~Signature_~'
New-InstallerTable RegLocator '~Signature_~ CHAR(72) NOT NULL, ~Root~ SHORT NOT NULL, ~Key~ CHAR(255) NOT NULL, ~Name~ CHAR(255), ~Type~ SHORT' '~Signature_~'
Add-InstallerRow Registry 'Registry,Root,Key,Name,Value,Component_' "'FolderValue',2,'Software\RustyHistorian\Installer','InstallLocation','[INSTALLDIR]','c$adminIndex'"
Add-InstallerRow RegLocator 'Signature_,Root,Key,Name,Type' "'Location',2,'Software\RustyHistorian\Installer','InstallLocation',18"
Add-InstallerRow RegLocator 'Signature_,Root,Key,Name,Type' "'Framework',2,'SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full','Release',18"
Add-InstallerRow AppSearch 'Property,Signature_' "'INSTALLDIR','Location'"
Add-InstallerRow AppSearch 'Property,Signature_' "'FRAMEWORK','Framework'"
New-InstallerTable Signature '~Signature~ CHAR(72) NOT NULL, ~FileName~ CHAR(255) NOT NULL, ~MinVersion~ CHAR(20), ~MaxVersion~ CHAR(20), ~MinSize~ LONG, ~MaxSize~ LONG, ~MinDate~ LONG, ~MaxDate~ LONG, ~Languages~ CHAR(255)' '~Signature~'
New-InstallerTable DrLocator '~Signature_~ CHAR(72) NOT NULL, ~Parent~ CHAR(72), ~Path~ CHAR(255), ~Depth~ SHORT' '~Signature_~,~Parent~,~Path~'
Add-InstallerRow Signature 'Signature,FileName' "'Runtime','VCRUNT~1.DLL|vcruntime140.dll'"
Add-InstallerRow DrLocator 'Signature_,Path,Depth' "'Runtime','[System64Folder]',0"
Add-InstallerRow AppSearch 'Property,Signature_' "'VCFOUND','Runtime'"
New-InstallerTable LaunchCondition '~Condition~ CHAR(255) NOT NULL, ~Description~ CHAR(255) NOT NULL LOCALIZABLE' '~Condition~'
Add-InstallerRow LaunchCondition 'Condition,Description' "'Installed OR (VersionNT64 AND NOT NEWER)','Requires x64 Windows. Remove newer software only after preserving the data and reading the recovery guide.'"
Add-InstallerRow LaunchCondition 'Condition,Description' "'Installed OR FRAMEWORK','Enable Microsoft .NET Framework 4.8 or newer and run Setup again.'"
Add-InstallerRow LaunchCondition 'Condition,Description' "'Installed OR VCFOUND','Install the Microsoft Visual C++ x64 Redistributable from https://aka.ms/vs/17/release/vc_redist.x64.exe and run Setup again.'"
New-InstallerTable InstallUISequence '~Action~ CHAR(72) NOT NULL, ~Condition~ CHAR(255), ~Sequence~ SHORT' '~Action~'
New-InstallerTable CustomAction '~Action~ CHAR(72) NOT NULL, ~Type~ SHORT NOT NULL, ~Source~ CHAR(72), ~Target~ CHAR(255), ~ExtendedType~ LONG' '~Action~'
function Add-Sequence($Table,$Name,$Order,$When='1') {
    Add-InstallerRow $Table 'Action,Condition,Sequence' "'$Name','$When',$Order"
}
Add-InstallerRow CustomAction 'Action,Type,Source,Target' "'DefaultData',51,'DATADIR','[CommonAppDataFolder]RustyHistorian\data'"
Add-InstallerRow CustomAction 'Action,Type,Source,Target' "'DefaultOwner',51,'RHOWNER','[UserSID]'"
foreach($table in 'InstallUISequence','InstallExecuteSequence'){
    Add-Sequence $table FindRelatedProducts 25
    Add-Sequence $table AppSearch 50
    Add-Sequence $table LaunchConditions 100
    Add-Sequence $table DefaultData 1010 'NOT DATADIR'
    Add-Sequence $table DefaultOwner 1020 'NOT RHOWNER'
}
Add-Sequence InstallExecuteSequence RemoveExistingProducts 1510 'PREVIOUS'
$install = 'NOT (REMOVE="ALL")'
$remove = 'REMOVE="ALL"'
foreach($row in @(
    @('Rollback',3330,1520,'1'),
    @('Prepare',3074,1530,$install),
    @('Remove',3074,1540,$remove),
    @('Configure',3074,5700,$install),
    @('Commit',3586,6500,'1')
)){
    $action,$type,$order,$when = $row
    $argsText=$action.ToLowerInvariant()+' "[INSTALLDIR]|" "[DATADIR]" "[RHOWNER]" "[RHPORT]" "[PREVIOUS]"'
    Add-InstallerRow CustomAction 'Action,Type,Source,Target' "'RH$action',$type,'Setup','$argsText'"
    Add-Sequence InstallExecuteSequence "RH$action" $order $when
}
# The full-UI Finish event runs this immediate action in the interactive account.
# Wait for the checked launcher, never for the lifetime of the desktop window.
Add-InstallerRow CustomAction 'Action,Type,Source,Target' "'LaunchAdmin',2,'Setup','launch'"
. "$PSScriptRoot/wizard.ps1"
