# RC2 installation and recovery

## Tagged packages

[Protected tag `v1.0.0-rc.2`](https://github.com/dim-zografos/rustyhistorian/tree/v1.0.0-rc.2) · [Commit 2508a8c](https://github.com/dim-zografos/rustyhistorian/commit/2508a8c09d2c51bfb663395a7bde1cd0c8c88cd7) · [Engineering checks](https://github.com/dim-zografos/rustyhistorian/actions/runs/53217994367) · [Tagged workflow](https://github.com/dim-zografos/rustyhistorian/actions/runs/53220111660)

Eight jobs passed. The two build jobs checked the server, desktop, installers, portable archives and inventories. The two exchange jobs restored backups across Windows and Ubuntu in both directions. The three installed service jobs and one Windows wizard job used the packages from this run. External provenance attestation was skipped. The packages are unsigned.

| Installed system | Checked behavior | Submitted values/s | Retained after restart and restore |
|---|---|---:|---:|
| [Windows Server 2022](https://github.com/dim-zografos/rustyhistorian/actions/runs/53220111660/job/164816760232) | Default MSI paths, SCM, repair, reinstall and removal | 100.5 | 320 |
| [Windows Server 2025](https://github.com/dim-zografos/rustyhistorian/actions/runs/53220111660/job/164816760304) | Custom paths and data volume, RC1 payload upgrade and rollback, SCM | 101.4 | 320 |
| [Ubuntu 24.04](https://github.com/dim-zografos/rustyhistorian/actions/runs/53220111660/job/164816760243) | APT with recommended libraries, systemd, X11 under Xvfb, reinstall and removal | 86.3 | 320 |

The [Windows wizard test](https://github.com/dim-zografos/rustyhistorian/actions/runs/53220111660/job/164816760206) launched Administration from **Finish** on a separate Server 2022 VM. It checked the operator and profile, closed the window and confirmed the service still accepted measurements.

Each lifecycle sent 500 synthetic readings on 10 tags with unlimited retention. Six signals used live policies and four used lossless ingestion. The service retained 319 originals and filtered 181. A late backfill added one. Exact retries added none. The [independent client](../../tests/installed-process.mjs) checked timestamps, typed values, quality and both history views after service restart and separate restore. No busy retries were needed. The rates above count every submitted value over a short interval. See the [earlier Windows foreground benchmarks](daily-validation.md) for a different executable and workload.

The hosted machines included development tools. See [remaining checks](#boundaries) before planning an isolated evaluation. The [installed protocol](../../tests/installed-candidate.md) describes the scope of each test.

### SHA-256 for the tagged build

Both delivery archives matched their Actions digests. The expanded Windows manifest covered 23 files and the SBOM listed 394 components. Linux covered 24 files and 412 components. The ten delivery files matched their uploaded GitHub digests. Obtain this record through a trusted channel. Checksums alone cannot identify the publisher.

| File | SHA-256 |
|---|---|
| `rustyhistorian-1.0.0-rc.2-windows-x86_64.msi` | `72986594a66bed4e074c58b19bd9d98f0ca7ae3acfb0e9fecebbf9f3dccf3436` |
| `rustyhistorian-1.0.0-rc.2-windows-x86_64.zip` | `b7e3b67267422aed7aa09d4a17042e040b43429ebd5c76537dbbc8dc6b856d67` |
| `rustyhistorian-1.0.0-rc.2-windows-x86_64-SHA256SUMS` | `1a4be0e6fd249f6f9d1bd94d4ed8fae338f4b5920c5dbc1715a0788700619f24` |
| `rustyhistorian-1.0.0-rc.2-windows-x86_64-build.json` | `c9c9ec829c9584d9b24ea4102a8776e655c8047a276ea11a4e3244ea041e34a8` |
| `rustyhistorian-1.0.0-rc.2-windows-x86_64-sbom.cdx.json` | `d57b3ca37eb1721931efce59a43b26ef76df87ecb2a8fc49baa515621243509f` |
| `rustyhistorian_1.0.0-rc.2_amd64.deb` | `407874165e97f744de45016e3953b745d2fac6cf6299e58b9f56236480cdf504` |
| `rustyhistorian-1.0.0-rc.2-linux-x86_64.tar.gz` | `258cb1ffc43170c570077c39fc83427a0830586530d63e3b3e1bbd2c5d37bbeb` |
| `rustyhistorian-1.0.0-rc.2-linux-x86_64-SHA256SUMS` | `109e1c36f36e6d72361e8d92edd8e26e9eadc06b57bc7c689e453e11ae92f62a` |
| `rustyhistorian-1.0.0-rc.2-linux-x86_64-build.json` | `6da962422f5993e1ac172f293b0e8e2e23d1057e0392db3a7fa9ce2ebf9a4c5a` |
| `rustyhistorian-1.0.0-rc.2-linux-x86_64-sbom.cdx.json` | `b9184d504224ab9f5ec55f1d3c4b32116ea6be7e207b24dfac5abe0f7eea6f59` |

## Earlier installed rehearsal

31 December 2026 · [Source fc17124](https://github.com/dim-zografos/rustyhistorian/commit/fc17124a14a99e5b5b6fbbe740796c960f08f1ed) · [Engineering checks](https://github.com/dim-zografos/rustyhistorian/actions/runs/52983994909) · [Installed packages](https://github.com/dim-zografos/rustyhistorian/actions/runs/52984026148)

## Results

The protected main workflow built the server and native desktop with Rust 1.101.0. All six required checks passed. Both synthetic backup exchanges succeeded, including the live WAL suffix. Windows Server 2022 consumed the Ubuntu backup and Ubuntu consumed the Windows backup. The Windows 11 job was skipped.

| Target | Installed verification | Submitted signals/s | Reconciled observations |
|---|---|---:|---:|
| [Server 2022 Datacenter 20348](https://github.com/dim-zografos/rustyhistorian/actions/runs/52984026148/job/164064086572) | Default MSI, SCM, restart, backup and separate restore, repair, reinstall and removal | 100.8 | 320 |
| [Server 2025 Datacenter 26100](https://github.com/dim-zografos/rustyhistorian/actions/runs/52984026148/job/164064086593) | Same MSI checks, failed RC1 payload upgrade with rollback, successful upgrade, custom Program Files path and D drive | 101.5 | 320 |
| [Ubuntu 24.04.5 LTS](https://github.com/dim-zografos/rustyhistorian/actions/runs/52984026148/job/164064086651) | DEB, setup helper, systemd, restart, backup and separate restore, reinstall and removal | 101.8 | 320 |

The [independent process client](../../tests/installed-process.mjs) scheduled 50 acquisitions of 10 signals at 100 ms intervals. Elapsed time ended at the last response, so a short run can report slightly more than 100 submissions per second. Six signals used live recording and four used the lossless endpoint. The 500 inputs yielded 319 retained observations and 181 policy exclusions, followed by one separate backfill. Intentional retries added no observations. No busy retries were needed. The client checked typed values, original status, event timestamps, both history views, retry outcomes and scoped access. Both deployment paths used unlimited retention. This exercise cannot establish sustained throughput. See the [separate foreground evidence](daily-validation.md).

## Artifact identity

The following hashes apply only to the 31 December rehearsal. Never distribute these files as the final release candidate.

| Rehearsal artifact | SHA-256 |
|---|---|
| Windows MSI | `7a0673d6031202e0516d0fd272a61d09db52b8484db81015bb689673c1d9675e` |
| Windows ZIP | `92c5beb4e691b770060427113cb1d2814a89b36b38b70f5ff7c76f3e60c5d6f0` |
| Windows service | `7537ec6fffc7048c57f84269f38fd1f75ff9c9003190a0e3f1e521914118c64e` |
| Windows Administration | `fcbabc8daf35576dc02ef1873bfc89df3b618116f0a5dbb013366ba1afe1e3d3` |
| Ubuntu DEB | `c57f2725ce28481ec8d7566794323b64cbe81e7ddd65e595d6bf8526a1a3ab04` |
| Linux tar.gz | `bf53ff825121e975a59f7bf04ce7789c46432fc73355c04e4a1cd59bea861005` |
| Linux service | `3a560ee6744e6c07b88d88ba0599e3b7714f0f541795f1ec5d4d01a9dac72aba` |
| Linux Administration | `ecc8e64a2770a46d73bf79bfe834b10e901957bf4446df518762e7d491f542fb` |

Both downloaded Actions archives matched the GitHub digests. The extracted Windows manifest covered 22 files and the combined SBOM included 388 components. Ubuntu had 23 files and 407 components. The local RustSec refresh at b1fd81997 reported two maintenance warnings in the service graph for chrono and chrono-tz. No desktop advisory was reported. Refresh before promotion.

## Follow-up assembly

At [dbe60df](https://github.com/dim-zografos/rustyhistorian/commit/dbe60dffbad13184e0ca9952822e37b5d1689511), [engineering and backup exchange](https://github.com/dim-zografos/rustyhistorian/actions/runs/52991872089) passed again. The [follow-up installation run](https://github.com/dim-zografos/rustyhistorian/actions/runs/52991893096) verified both assemblies with the new independent sender. All three service lifecycles passed again. The separate [interactive wizard test](https://github.com/dim-zografos/rustyhistorian/actions/runs/52991893096/job/164087338145) reached the installation summary, then timed out before confirming completion. The overall run failed. Do not promote that assembly.

The [diagnostic comparison](../../.github/workflows/wizard-review.yml) takes a successful Windows assembly from a specified owner-run rehearsal on an ancestor of protected main. It checks matching application sources and compares the existing MSI with a rebuilt installer in separate hosted VMs. It publishes nothing and cannot qualify release packages. Run the full installer and tagged checks on the final revision.

## Windows launch diagnosis

On 1 January 2027 the [original installer](https://github.com/dim-zografos/rustyhistorian/actions/runs/53203385239/job/164755438374) stalled again after the installation summary with MSI error 2863. The [rebuilt installer](https://github.com/dim-zografos/rustyhistorian/actions/runs/53203385239/job/164755438730) used the same application payload with the focus cycle repaired. It reached Finish in about five seconds from Install. The log recorded the launch action, the interactive session was available and the installed profile authenticated to the native writer. No Administration process survived. A direct launch reported that the OpenGL renderer required OpenGL 2.0 or later.

Both jobs failed. The Windows renderer change in [ADR 0040](../adr/0040-local-administration.md#technology) requires a fresh installation run. Keep the wizard check independent from the headless profile probe and the engineering build's synthetic window capture.

## Ubuntu desktop dependency

The [first Ubuntu rendering check](https://github.com/dim-zografos/rustyhistorian/actions/runs/53204428141/job/164758731115) passed the desktop unit tests and credential probe but could not load libxkbcommon-x11 during X11 startup. The DEB now recommends the X11 keyboard library and the platform display libraries. The test uses APT to resolve recommendations before checking the installed client in an isolated Xvfb session. The standalone service remains usable on a headless installation.

## Installed graphics rehearsal

[Revision 258acdc](https://github.com/dim-zografos/rustyhistorian/commit/258acdc8abfadee540420db70447b105d9bc417d) passed [engineering and both backup exchanges](https://github.com/dim-zografos/rustyhistorian/actions/runs/53207897158). All three service tests reconciled 320 retained observations after restart and restore with zero busy retries. The short synthetic workload above submitted 100.2 values/s on [Server 2022](https://github.com/dim-zografos/rustyhistorian/actions/runs/53207923122/job/164778225937), 101.6 on [Server 2025](https://github.com/dim-zografos/rustyhistorian/actions/runs/53207923122/job/164778226001) and 101.8 on [Ubuntu 24.04](https://github.com/dim-zografos/rustyhistorian/actions/runs/53207923122/job/164778225914). The DEB supplied the recommended libraries through APT and the installed X11 window rendered and closed normally under Xvfb.

The [interactive Windows run](https://github.com/dim-zografos/rustyhistorian/actions/runs/53207923122/job/164778225963) recorded LaunchAdmin, authenticated the operator and successfully opened a responsive Direct3D window by direct launch. No process remained after the original Finish action. The overall run failed. A record of the asynchronous launch alone cannot explain why the process was missing. Do not distribute that installer.

## Checked launcher and service verification

The [paired test](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213463508) used the same application payload on two machines. The [previous action](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213463508/job/164787436852) logged 1631 and no surviving desktop process. The [checked launcher](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213463508/job/164787437057) opened the interactive user's window, verified the managed profile and closed normally. The comparison as a whole failed on the original installer.

A [fresh build and installation](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213653876) at `858d8cb` passed both assemblies, the [Windows wizard](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213653876/job/164794799495) and all three service lifecycles. The wizard test verified the interactive account, session and profile, closed the window and then exercised ingestion. All three service tests reconciled 320 retained observations after restart and restore without busy retries.

| Platform | Submitted values/s | Extra coverage |
| --- | ---: | --- |
| [Windows Server 2022](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213653876/job/164794799482) | 100.7 | Default MSI installation and SCM |
| [Windows Server 2025](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213653876/job/164794799483) | 101.4 | Custom paths, failed upgrade recovery and RC1 payload upgrade |
| [Ubuntu 24.04](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213653876/job/164794799696) | 101.8 | APT dependencies, systemd and an installed X11 window under Xvfb |

Keep the successful installation record separate from the [failed Linux collector test](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213443097/job/164787362918) on the same revision. The [tagged packages](#tagged-packages) include the subsequent collector fix.

## Boundaries

These ephemeral hosts had development tools installed and ran with administrative test privileges. The native Administration probe authenticated with the generated profile and checked writer readiness. The first run used silent installation. Physical desktop interaction, alternate-credential UAC, startup on a development-tool-free system, real reboot, Windows 11 and physical faults remain unverified. Automatic startup configuration and service restart measure different behaviors from boot. Test the final package with the [installed protocol](../../tests/installed-candidate.md) and preserve the original store during recovery drills.
