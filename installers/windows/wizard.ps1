# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0
# MSI native controls, including keyboard navigation and a modeless progress page.
New-InstallerTable TextStyle '~TextStyle~ CHAR(72) NOT NULL, ~FaceName~ CHAR(32) NOT NULL, ~Size~ SHORT NOT NULL, ~Color~ LONG, ~StyleBits~ SHORT' '~TextStyle~'
Add-InstallerRow TextStyle 'TextStyle,FaceName,Size' "'Normal','Segoe UI',9"
Add-InstallerRow TextStyle 'TextStyle,FaceName,Size,StyleBits' "'Heading','Segoe UI',13,1"
New-InstallerTable Dialog '~Dialog~ CHAR(72) NOT NULL, ~HCentering~ SHORT NOT NULL, ~VCentering~ SHORT NOT NULL, ~Width~ SHORT NOT NULL, ~Height~ SHORT NOT NULL, ~Attributes~ LONG, ~Title~ CHAR(128) LOCALIZABLE, ~Control_First~ CHAR(50) NOT NULL, ~Control_Default~ CHAR(50), ~Control_Cancel~ CHAR(50)' '~Dialog~'
New-InstallerTable Control '~Dialog_~ CHAR(72) NOT NULL, ~Control~ CHAR(50) NOT NULL, ~Type~ CHAR(20) NOT NULL, ~X~ SHORT NOT NULL, ~Y~ SHORT NOT NULL, ~Width~ SHORT NOT NULL, ~Height~ SHORT NOT NULL, ~Attributes~ LONG, ~Property~ CHAR(72), ~Text~ CHAR(0) LOCALIZABLE, ~Control_Next~ CHAR(50), ~Help~ CHAR(50) LOCALIZABLE' '~Dialog_~,~Control~'
New-InstallerTable ControlEvent '~Dialog_~ CHAR(72) NOT NULL, ~Control_~ CHAR(50) NOT NULL, ~Event~ CHAR(50) NOT NULL, ~Argument~ CHAR(255) NOT NULL, ~Condition~ CHAR(255), ~Ordering~ SHORT' '~Dialog_~,~Control_~,~Event~,~Argument~,~Condition~'
New-InstallerTable EventMapping '~Dialog_~ CHAR(72) NOT NULL, ~Control_~ CHAR(50) NOT NULL, ~Event~ CHAR(50) NOT NULL, ~Attribute~ CHAR(50) NOT NULL' '~Dialog_~,~Control_~,~Event~'
New-InstallerTable CheckBox '~Property~ CHAR(72) NOT NULL, ~Value~ CHAR(64)' '~Property~'
foreach($prop in 'DESKTOP','OPENADMIN'){Add-InstallerRow CheckBox 'Property,Value' "'$prop','1'"}
$tabOrder=@{}
$initial=@{}
function Add-Control($Id,$Kind,$X,$Y,$Width,$Height,$Text,$Next='',$Property='',$Flags=3) {
    if ($Kind -in 'Edit','CheckBox','PushButton') { $tabOrder[$page][$Id]=$Next }
    $cols='Dialog_,Control,Type,X,Y,Width,Height,Attributes'
    $vals="'$page','$Id','$Kind',$X,$Y,$Width,$Height,$Flags"
    if($Text){$cols+=',Text';$vals+=",'$Text'"}
    if($Next){$cols+=',Control_Next';$vals+=",'$Next'"}
    if($Property){$cols+=',Property';$vals+=",'$Property'"}
    Add-InstallerRow Control $cols $vals
}
function Add-Event($Id,$Event,$Argument,$Position=1,$Condition='1') {
    Add-InstallerRow ControlEvent 'Dialog_,Control_,Event,Argument,Condition,Ordering' "'$page','$Id','$Event','$Argument','$Condition',$Position"
}
$pages=[ordered]@{
    Welcome='Welcome to RustyHistorian';License='Apache License 2.0';Folders='Installation folders'
    Settings='Local access';Summary='Ready to install';Progress='Installing RustyHistorian'
    Finish='Setup complete';Failed='Setup did not complete'
}
$names=@($pages.Keys)
foreach($page in $names) {
    $index=$names.IndexOf($page)
    $flags=if ($page -eq 'Progress'){1}else{3}
    $first=switch($page){Folders{'Program'} Settings{'Port'} Finish{'Open'} Progress{'Cancel'} default{'Next'}}
    $tabOrder[$page]=@{}
    $initial[$page]=$first
    $cancel=if($index -ge 6){'Next'}else{'Cancel'}
    $default=if($page -eq 'Progress'){'Cancel'}else{'Next'}
    Add-InstallerRow Dialog 'Dialog,HCentering,VCentering,Width,Height,Attributes,Title,Control_First,Control_Default,Control_Cancel' "'$page',50,50,400,270,$flags,'RustyHistorian 1.0.0-rc.2 Setup','$first','$default','$cancel'"
    Add-Control Logo Icon 16 11 32 32 Mark '' '' 5242881
    Add-Control Heading Text 58 16 322 22 ("{&Heading}"+$pages[$page])
    Add-Control Top Line 0 52 400 1 ''
    Add-Control Bottom Line 0 226 400 1 ''
    switch ($page) {
        Welcome {
            Add-Control Info Text 22 70 354 135 'RustyHistorian 1.0.0-rc.2 by Dimitrios Zografos.[\r][\n][\r][\n]Install a local historian service and RustyHistorian Administration. The service runs when Administration is closed.[\r][\n][\r][\n]This unsigned release candidate is for evaluation. Back up existing installations before continuing.'
        }
        License {
            Add-Control Info Text 22 70 354 140 'Copyright 2026 Dimitrios Zografos.[\r][\n][\r][\n]RustyHistorian is licensed under the Apache License, Version 2.0. The software is provided without warranties. See the installed LICENSE, NOTICE and THIRD-PARTY-LICENSES.txt for terms and attribution.[\r][\n][\r][\n]https://www.apache.org/licenses/LICENSE-2.0'
        }
        Folders {
            Add-Control ProgramLabel Text 22 63 356 16 'Application folder under Program Files'
            Add-Control Program Edit 22 81 354 18 '{110}' Data INSTALLDIR
            Add-Control DataLabel Text 22 108 356 16 'Historian data on a local NTFS volume'
            Add-Control Data Edit 22 126 354 18 '{110}' Next DATADIR
            Add-Control Help Text 22 154 356 60 'For another volume use a new folder such as D:\RustyHistorian\data. Allow 9 GiB free on each volume. Setup reuses registered data and settings on reinstallation.'
        }
        Settings {
            Add-Control Info Text 22 65 354 52 'Local connections use mutual TLS at 127.0.0.1. Setup creates separate credentials for Administration and a local collector. No firewall rules will change.'
            Add-Control PortLabel Text 22 125 205 18 'Local HTTPS port (1024 to 65535)'
            Add-Control Port Edit 235 123 75 18 '{5}' Desk RHPORT
            Add-Control Desk CheckBox 22 157 355 20 'Add a desktop shortcut for Administration' Next DESKTOP
            Add-Control Identity Text 22 187 355 28 'Administration user SID   [RHOWNER]'
        }
        Summary {
            Add-Control Info Text 22 68 355 148 'Application    [INSTALLDIR][\r][\n]Data    [DATADIR][\r][\n]Endpoint    https://127.0.0.1:[RHPORT][\r][\n][\r][\n]The RustyHistorian service will start automatically under Local Service. Setup preserves registered data and credentials. Existing installations retain their original data folder and port.'
        }
        Progress {
            Add-Control Info Text 22 78 355 46 'Windows Installer is applying the selected settings. Local key generation and recovery may take a few minutes.'
            Add-Control Bar ProgressBar 22 133 355 14 ''
            Add-InstallerRow EventMapping 'Dialog_,Control_,Event,Attribute' "'Progress','Bar','SetProgress','Progress'"
        }
        Finish {
            Add-Control Info Text 22 76 354 65 'The service and native writer are ready. Open RustyHistorian Administration from the Start menu to create tags and inspect local history.'
            Add-Control Open CheckBox 22 151 354 20 'Launch RustyHistorian Administration' Next OPENADMIN
            Add-Event Next DoAction LaunchAdmin 1 OPENADMIN
        }
        Failed {
            Add-Control Info Text 22 76 354 134 'Check the destination, available space, .NET Framework 4.8 and the local port. For service setup failures inspect LastFailure in HKLM\SOFTWARE\RustyHistorian\Setup. Preserve all existing data and credentials before retrying.'
        }
    }
    if ($index -lt 6) {
        Add-Control Cancel PushButton 319 238 64 19 Cancel $first
        Add-Event Cancel EndDialog Exit
    }
    if ($index -lt 5) {
        if ($index -gt 0) {
            Add-Control Back PushButton 175 238 64 19 '< &Back' Cancel
            Add-Event Back NewDialog $names[$index-1]
        }
        $nextTab=if($index){'Back'}else{'Cancel'}
        $label=if($page -eq 'Summary'){'&Install'}else{'&Next >'}
        Add-Control Next PushButton 245 238 64 19 $label $nextTab
        if ($page -eq 'Folders'){ Add-Event Next SetTargetPath INSTALLDIR }
        if ($index -lt 4) {Add-Event Next NewDialog $names[$index+1] 2}
        else {Add-Event Next EndDialog Return}
    } elseif ($index -ge 6) {
        Add-Control Next PushButton 319 238 64 19 '&Finish' $first
        Add-Event Next EndDialog Return 2
    }
}
# A static label has no next control. Never enter a keyboard cycle through one.
foreach($dialog in $names){
    $links=$tabOrder[$dialog]
    $start=$initial[$dialog]
    $visited=@{}
    $current=$start
    while($current -and $links.ContainsKey($current) -and !$visited.ContainsKey($current)){
        $visited[$current]=$true
        $current=$links[$current]
    }
    if ($current -cne $start -or $visited.Count -ne $links.Count) {
        throw "Invalid wizard tab order on $dialog"
    }
}
foreach($action in 'CostInitialize','FileCost','CostFinalize'){
    Add-Sequence InstallUISequence $action $actions[$action]
}
Add-Sequence InstallUISequence Welcome 1200 'NOT Installed'
Add-Sequence InstallUISequence Progress 1250 'NOT Installed'
Add-Sequence InstallUISequence ExecuteAction 1300
Add-Sequence InstallUISequence Finish -1 'NOT Installed AND NOT REMOVE'
Add-Sequence InstallUISequence Failed -3
