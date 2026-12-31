#requires -Version 5.1
#requires -RunAsAdministrator
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

# Windows PowerShell for the inbox UI Automation assemblies. Never handle elevation prompts.
$ErrorActionPreference='Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'dim-zografos/rustyhistorian' -or $env:GITHUB_ACTOR -cne 'dim-zografos' -or
    $env:GITHUB_TRIGGERING_ACTOR -cne $env:GITHUB_ACTOR -or $env:GITHUB_EVENT_NAME -cne 'workflow_dispatch' -or
    $env:GITHUB_REF_PROTECTED -ne 'true' -or $env:GITHUB_REF -cnotin @('refs/heads/main','refs/tags/v1.0.0-rc.2') -or
    (Get-CimInstance Win32_OperatingSystem).Caption -notmatch 'Windows Server 2022') {
    throw 'Only run on an isolated owner-dispatched hosted Windows Server 2022 runner'
}
$base=Join-Path $env:ProgramFiles RustyHistorian
$root=Join-Path $env:ProgramData RustyHistorian
if((Test-Path $base) -or (Test-Path $root) -or (Get-Service RustyHistorian -ErrorAction SilentlyContinue) -or
    (Get-Process rustyhistorian-admin -ErrorAction SilentlyContinue)){throw 'Fresh hosted VM required'}
$msi=(Resolve-Path 'bundle/rustyhistorian-1.0.0-rc.2-windows-x86_64.msi').Path
$log=Join-Path $env:RUNNER_TEMP 'wizard.log'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$children=[System.Windows.Automation.TreeScope]::Children
$descendants=[System.Windows.Automation.TreeScope]::Descendants
$title='RustyHistorian 1.0.0-rc.2 Setup'
$match=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$title)
function Wait-SetupPage([string]$Heading,[string]$Button){
    $end=[DateTime]::UtcNow.AddSeconds(150)
    do{
        Start-Sleep -Milliseconds 400
        if($installer.HasExited){throw "Setup exited before $Heading with $($installer.ExitCode)"}
        $dialogs=[System.Windows.Automation.AutomationElement]::RootElement.FindAll($children,$match)
        foreach($dialog in $dialogs) {
            try {
                if((Get-Process -Id $dialog.Current.ProcessId).ProcessName -ne 'msiexec'){continue}
                $items=$dialog.FindAll($descendants,[System.Windows.Automation.Condition]::TrueCondition)
                $found=$false
                $control=$null
                foreach($item in $items){
                    if($item.Current.Name -like "*$Heading*"){$found=$true}
                    if($item.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button -and
                        $item.Current.Name.Replace('&','') -like "$Button*" -and $item.Current.IsEnabled){$control=$item}
                }
                if($found -and $control){
                    Write-Output "Verified wizard page $Heading"
                    if($Heading -eq 'Setup complete'){
                        $box=$items | Where-Object {$_.Current.Name -eq 'Launch RustyHistorian Administration'}
                        $toggle=$box.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
                        if($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::Off){$toggle.Toggle()}
                        if($toggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::On){throw 'Launch checkbox failed'}
                    }
                    $control.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
                    return
                }
            } catch [System.Windows.Automation.ElementNotAvailableException] {continue}
        }
    }while([DateTime]::UtcNow -lt $end)
    # Only emit state names and error numbers. Full installer logs can contain local paths and SIDs.
    foreach($dialog in $dialogs) {
        foreach($item in $dialog.FindAll($descendants,[System.Windows.Automation.Condition]::TrueCondition)){
            if ($item.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button) {
                Write-Output ("Setup button "+$item.Current.Name.Replace('&','')+" enabled="+$item.Current.IsEnabled)
            }
        }
    }
    if (Test-Path -LiteralPath $log){
        Get-Content -LiteralPath $log | ForEach-Object {
            if ($_ -match '(Action (?:start|ended) [0-9:]+: [A-Za-z0-9_.]+|(?:[Ee]rror|Note: 1:) [0-9]{3,5}|Return value [0-9]|[A-Za-z]+ dialog created)'){$Matches[1]}
        } | Select-Object -Last 25
    }
    $state=Get-Service RustyHistorian -ErrorAction SilentlyContinue
    if ($state){Write-Output ("Service state "+$state.Status)}
    $failure=Get-ItemPropertyValue 'HKLM:\SOFTWARE\RustyHistorian\Setup' LastFailure -ErrorAction SilentlyContinue
    if ($failure){Write-Output $failure}
    throw "Unable to verify wizard page $Heading"
}
$system=Join-Path $env:SystemRoot System32
# Limit the interactive launcher's search path to inbox Windows tools.
$prior=$env:Path
try {
    $env:Path="$system;$env:SystemRoot"
    $installer=Start-Process "$system\msiexec.exe" -ArgumentList @('/i',('"'+$msi+'"'),'/norestart','/L*v',('"'+$log+'"')) -PassThru
    foreach($page in 'Welcome to RustyHistorian','Apache License 2.0','Installation folders','Local access'){
        Wait-SetupPage $page Next
    }
    Wait-SetupPage 'Ready to install' Install
    Wait-SetupPage 'Setup complete' Finish
    if(!$installer.WaitForExit(30000) -or $installer.ExitCode){throw 'Wizard did not finish normally'}
    $desktop=Join-Path $base 'rustyhistorian-admin.exe'
    $deadline=[DateTime]::UtcNow.AddSeconds(40)
    do {
        Start-Sleep -Milliseconds 500
        $app=Get-Process rustyhistorian-admin -ErrorAction SilentlyContinue |
            Where-Object {$_.Path -eq $desktop -and $_.MainWindowHandle -ne 0}
    }while(!$app -and [DateTime]::UtcNow -lt $deadline)
    if(!$app -or @($app).Count -ne 1 -or !$app.Responding){throw 'No responsive native window. Check interactive session and OpenGL.'}
    $profile=Join-Path $root 'access\admin.json'
    $probe=Start-Process $desktop -ArgumentList ('--probe "'+$profile+'"') -WindowStyle Hidden -Wait -PassThru
    if($probe.ExitCode){throw 'Installed credentials failed'}
    if(!$app.CloseMainWindow() -or !$app.WaitForExit(20000) -or $app.ExitCode){throw 'Desktop did not close normally'}
    if((Get-Service RustyHistorian).Status -ne 'Running'){throw 'Service stopped with desktop'}
} finally {
    $env:Path=$prior
}
node tests/installed-process.mjs $root seed
if($LASTEXITCODE){throw 'Ingestion after desktop exit failed'}
$remove=Start-Process "$system\msiexec.exe" -WindowStyle Hidden -Wait -PassThru -ArgumentList @('/x',('"'+$msi+'"'),'/qn','/norestart')
if($remove.ExitCode -or (Test-Path $desktop) -or !(Test-Path "$root\data\wal\commits.rhi")){throw 'Removal failed'}
Write-Output 'Wizard, native window launch, profile probe, normal close and independent ingestion verified.'
