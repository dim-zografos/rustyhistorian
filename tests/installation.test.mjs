// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
const source = path => readFileSync(path,'utf8');

test('Administration ships in both locked native builds, the SBOM and all verified packages',()=>{
  for (const file of ['installers/windows/package.ps1','installers/linux/package.sh',
    'scripts/release-inventory.mjs','scripts/verify-package.mjs']) {
    assert(source(file).includes('rustyhistorian-admin'),file);
  }
  for(const name of ['installed','candidate']){
    const workflow=source('.github/workflows/'+name+'.yml');
    assert(workflow.includes('cargo build --manifest-path desktop/Cargo.toml --locked --release'),name);
    assert(workflow.includes('bash tests/hosted-linux.sh --deb'));
  }
  const main=source('desktop/src/main.rs');
  for(const signal of ['requires_recovery','low_space','backend','--version']) assert(main.includes(signal));
});

test('hosted native checks render the synthetic operator view without enabling capture in packages',()=>{
  const native=source('.github/workflows/engineering.yml').split('  native:\n')[1].split('  backup-exchange:\n')[0];
  assert(native.includes('--features screenshots'),'compile the QA renderer');
  assert(native.includes('xvfb-run -a'),'isolate the Ubuntu display');
  assert.match(native,/desktop-local\.mjs .*\.png/);
  for(const name of ['installed','candidate']){
    const workflow=source('.github/workflows/'+name+'.yml');
    assert.doesNotMatch(workflow,/--features[ =].*screenshots|--all-features/);
  }
});

test('Windows Administration can start without an OpenGL driver and Ubuntu keeps its native GL stack',()=>{
  const manifest=source('desktop/Cargo.toml');
  const targets=manifest.split(/^\[target\./m).slice(1);
  const windows=targets.find(s=>s.startsWith("'cfg(windows)'")) ?? '';
  const linux=targets.find(s=>s.startsWith("'cfg(not(windows))'")) ?? '';
  assert.match(windows,/^wgpu = .*"dx12"/m);
  assert.match(windows,/^eframe = .*"wgpu_no_default_features"/m);
  assert.doesNotMatch(windows,/"glow"|"gles"|"vulkan"/);
  assert.match(linux,/^eframe = .*"glow".*"wayland".*"x11"/m);
});

test('Ubuntu desktop dependencies reach both the build fixture and the installed X11 client',()=>{
  const control=source('installers/linux/control');
  const graphical=control.match(/^Recommends: (.+)$/m)[1].split(', ');
  for(const name of ['libgl1','libxkbcommon0','libxkbcommon-x11-0','libx11-6','libxi6','libxcursor1','libxrandr2']){
    assert(graphical.includes(name),name);
  }
  const workflow=source('.github/workflows/engineering.yml');
  assert(workflow.includes('libxkbcommon-x11-0'));
  const test=source('tests/hosted-linux.sh');
  assert.match(test,/apt-get .*--install-recommends .*"\.\/\$deb"/);
  assert(test.includes('xvfb-run -a'));
  assert(test.includes('dpkg --install "$deb"'),'retain in-place reinstall check');
});

test('Windows setup uses the installer registry for maintenance paths and checks prerequisites',()=>{
  const text=source('installers/windows/setup-tables.ps1');
  for(const field of ['AppSearch','RegLocator','vcruntime140.dll','InstallLocation']) assert(text.includes(field),field);
});

test('the installed UI rehearsal is owner-only and uses a same-run package on a fresh VM',()=>{
  for(const name of ['installed','candidate']){
    const workflow=source('.github/workflows/'+name+'.yml');
    assert(workflow.includes('tests/hosted-wizard.ps1'),name);
    const wizard=workflow.split('  wizard:\n')[1].split('\n  lifecycle:')[0];
    assert.match(wizard,/runs-on: windows-2022/);
    assert.match(wizard,/actions\/download-artifact@[a-f0-9]{40}/);
    assert.doesNotMatch(wizard,/self-hosted|secrets\.|: write|run-id:/);
  }
  const script=source('tests/hosted-wizard.ps1');
  for(const field of ['github-hosted','GITHUB_REF_PROTECTED','GITHUB_TRIGGERING_ACTOR','workflow_dispatch',
    'Windows Server 2022','Start-Process','CloseMainWindow','--probe','LaunchAdmin','Report-WindowFailure','-RedirectStandardError']) assert(script.includes(field),field);
});

test('Finish runs a checked, user-scoped launcher without passing MSI paths to a shell',()=>{
  const tables=source('installers/windows/setup-tables.ps1');
  assert(tables.includes("'LaunchAdmin',2,'Setup','launch'"),'synchronous embedded action');
  const setup=source('installers/windows/Lifecycle.cs');
  const launch=setup.split('static int LaunchAdmin()')[1]?.split('static void Execute(')[0];
  assert(launch);
  for (const guard of ['IsSystem','User.Value','OpenSubKey','InstallLocation','CheckDeployment','UseShellExecute = false','--profile','WaitForInputIdle']){
    assert(launch.includes(guard),guard);
  }
  assert.doesNotMatch(launch,/CreateSubKey|SetValue|RunAs|CreateNoWindow = true/i);
  assert(source('tests/hosted-wizard.ps1').includes('GetOwnerSid'));
});

test('every page uses a complete focus loop and Progress starts on its only interactive control',()=>{
  const text=source('installers/windows/wizard.ps1');
  assert(text.includes("Progress{'Cancel'}"));
  assert(text.includes("foreach($dialog in $names)"));
  assert(text.includes("Invalid wizard tab order"));
});

test('MSI includes native setup UI, transactional provisioning, shortcuts and rollback',()=>{
  const script=source('installers/windows/setup-tables.ps1')+source('installers/windows/wizard.ps1');
  for(const token of ['Welcome','License','Folders','Settings','Summary','Progress','Finish','Shortcut',
    'InstallUISequence','RemoveExistingProducts','UserSID','Rollback','3074','3330']) assert(script.includes(token),token);
  const setup=source('installers/windows/Setup.cs')+source('installers/windows/Lifecycle.cs');
  assert(!/cmd\.exe|powershell|openssl|Directory\.Delete|File\.Delete/i.test(setup));
  for (const token of ['127.0.0.1','SetAccessRuleProtection','ReparsePoint','--probe','LocalService',
    'CertificateRequest','check-config','register_source','AvailableFreeSpace']) assert(setup.includes(token),token);
});
