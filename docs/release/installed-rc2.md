# RC2 installed rehearsal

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

The release pipeline must repeat verification on the exact protected tag. These are rehearsal hashes. Never distribute these files as the final release candidate.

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

Keep the successful installation record separate from the [failed Linux collector test](https://github.com/dim-zografos/rustyhistorian/actions/runs/53213443097/job/164787362918) on the same revision. Repeat installed verification with the exact tagged assets.

## Boundaries

These ephemeral hosts had development tools installed and ran with administrative test privileges. The native Administration probe authenticated with the generated profile and checked writer readiness. The first run used silent installation. Physical desktop interaction, alternate-credential UAC, startup on a development-tool-free system, real reboot, Windows 11 and physical faults remain unverified. Automatic startup configuration and service restart measure different behaviors from boot. Test the final package with the [installed protocol](../../tests/installed-candidate.md) and preserve the original store during recovery drills.
