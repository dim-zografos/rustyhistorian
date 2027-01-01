#!/usr/bin/env bash
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

# Fresh GitHub-hosted VM only. The protected tag must exercise the actual DEB.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted &&
   ${GITHUB_REPOSITORY:-} == dim-zografos/rustyhistorian && ${GITHUB_ACTOR:-} == dim-zografos &&
   ${GITHUB_TRIGGERING_ACTOR:-} == dim-zografos &&
   ${GITHUB_EVENT_NAME:-} == workflow_dispatch ]] || exit 2
if [[ ${1:-} == --deb && $# == 1 ]]; then
    [[ ( ${GITHUB_REF:-} == refs/tags/v1.0.0-rc.2 || ${GITHUB_REF:-} == refs/heads/main ) && ${GITHUB_REF_PROTECTED:-} == true ]] || exit 2
    deb=bundle/rustyhistorian_1.0.0-rc.2_amd64.deb
else
    [[ $# == 0 && ${GITHUB_REF:-} == refs/heads/main ]] || exit 2
    deb=
fi
. /etc/os-release
[[ $ID == ubuntu && $VERSION_ID == 24.04 && $(uname -m) == x86_64 && $(cat /proc/1/comm) == systemd ]]
echo "$PRETTY_NAME $(uname -r)"
umask 077
unit=rustyhistorian.service
service=/usr/lib/systemd/system/$unit
binary=/usr/bin/rustyhistorian
conf=/etc/rustyhistorian
state=/var/lib/rustyhistorian
backup=/var/backups/rustyhistorian
restored=/var/lib/rustyhistorian-restored
drop=/etc/systemd/system/$unit.d
for path in "$binary" "$service" "$conf" "$state" "$backup" "$restored" "$drop"; do
    [[ ! -e $path && ! -L $path ]] || exit 3
done
if getent passwd rustyhistorian || getent group rustyhistorian || systemctl cat "$unit" 2>/dev/null; then exit 3; fi
lab=$(mktemp -d)
mkdir "$lab/bin"
tar -xzf bundle/rustyhistorian-1.0.0-rc.2-linux-x86_64.tar.gz -C "$lab/bin"
for file in rustyhistorian rustyhistorian-admin "$unit"; do cmp "bundle/$file" "$lab/bin/$file"; done
port=$(node tests/hosted-fixture.mjs "$lab/bin/rustyhistorian" "$lab" | tail -1)
[[ $port =~ ^[1-9][0-9]{0,4}$ ]]
if [[ -n $deb ]]; then
    # Resolve desktop recommendations exactly as in the graphical installation guide.
    sudo -n apt-get -o Acquire::Retries=3 update -qq
    sudo -n apt-get -o Acquire::Retries=3 install -y --install-recommends "./$deb"
    dpkg-query -W -f='${Status}\n' libxkbcommon-x11-0 | grep -Fx 'install ok installed'
    sudo -n apt-get -o Acquire::Retries=3 install -y --no-install-recommends xvfb xauth python3-xlib
    [[ $(dpkg-query -W -f='${Version}' rustyhistorian) == 1.0.0~rc.2-1 ]]
    cmp "$binary" bundle/rustyhistorian
    cmp /usr/bin/rustyhistorian-admin bundle/rustyhistorian-admin
    cmp "$service" "bundle/$unit"
else
    sudo -n install -m755 "$lab/bin/rustyhistorian" "$binary"
    sudo -n install -m644 "$lab/bin/$unit" "$service"
    sudo -n sh installers/linux/postinst configure
fi
[[ $(systemctl show -p FragmentPath --value "$unit" | xargs realpath) == "$(realpath "$service")" ]]
if systemctl is-active --quiet "$unit"; then exit 4; fi
if [[ -n $deb ]]; then
    sudo -n /usr/sbin/rustyhistorian-setup "$(id -un)"
    systemctl is-enabled "$unit"
    test "$(systemctl show -p User --value "$unit")" = rustyhistorian
    mkdir "$lab/access" "$lab/integration"
    cp /etc/rustyhistorian-local/access/* "$lab/access/"
    for file in ca.pem collector.key collector.pem; do
        sudo -n cat "/etc/rustyhistorian-local/integration/$file" > "$lab/integration/$file"
    done
    /usr/bin/rustyhistorian-admin --probe "$lab/access/admin.json"
    grep -Fx 'Exec=/usr/bin/rustyhistorian-admin --profile /etc/rustyhistorian-local/access/admin.json' /usr/share/applications/rustyhistorian.desktop
    env -u WAYLAND_DISPLAY xvfb-run -a /usr/bin/python3 -I tests/x11-window.py /usr/bin/rustyhistorian-admin --profile /etc/rustyhistorian-local/access/admin.json
    systemctl is-active "$unit"
    node tests/installed-process.mjs "$lab" seed
    sudo -n systemctl restart "$unit"
    node tests/installed-process.mjs "$lab" restart
    sudo -n dpkg --install "$deb"
    systemctl is-active "$unit"
    cmp /etc/rustyhistorian-local/access/operator.key "$lab/access/operator.key"
    sudo -n systemctl stop "$unit"
    sudo -n "$binary" restore "$backup/backup-process" "$restored"
    sudo -n chown -R rustyhistorian:rustyhistorian "$restored"
    sudo -n install -d -m755 "$drop"
    printf '[Service]\nExecStart=\nExecStart=%s serve %s %s/server.json\nReadWritePaths=%s\n' "$binary" "$restored" "$conf" "$restored" |
        sudo -n tee "$drop/lab.conf" >/dev/null
    sudo -n systemctl daemon-reload
    sudo -n systemctl start "$unit"
    node tests/installed-process.mjs "$lab" restore
    sudo -n systemctl stop "$unit"
    sudo -n unlink "$drop/lab.conf"
    sudo -n dpkg --remove rustyhistorian
    [[ ! -e $binary && ! -e $service && ! -e /usr/bin/rustyhistorian-admin ]]
    for path in "$state/wal/commits.rhi" "$restored/wal/commits.rhi" "$conf/server.key" "$backup/backup-process"; do
        sudo -n test -e "$path"
    done
    echo 'Native DEB initialization, restart, reinstall, restore and removal verified.'
    exit 0
fi
sudo -n install -m640 -g rustyhistorian "$lab"/{server.json,server.key,server.pem,ca.pem} "$conf/"
sudo -n install -d -o rustyhistorian -g rustyhistorian -m700 "$backup"
sudo -n cp -a "$lab/state/." "$state/"
sudo -n chown -R rustyhistorian:rustyhistorian "$state"
sudo -n install -d -m755 "$drop"
printf '[Service]\nReadWritePaths=%s\n' "$backup" | sudo -n tee "$drop/lab.conf" >/dev/null
sudo -n systemctl daemon-reload
sudo -n systemctl enable "$unit"
systemctl is-enabled "$unit"
check_phase() {
    local pid
    systemctl is-active "$unit"
    pid=$(systemctl show "$unit" -p MainPID --value)
    [[ $pid -gt 1 && $(ps -o user:32= -p "$pid" | xargs) == rustyhistorian ]]
    [[ $(sudo -n readlink "/proc/$pid/exe") == "$binary" ]]
    node tests/installed-client.mjs "$1" "$lab" "$port"
}
sudo -n systemctl start "$unit"
check_phase seed
sudo -n systemctl restart "$unit"
check_phase restart
sudo -n systemctl stop "$unit"
sudo -n "$binary" restore "$backup/backup-installed" "$restored"
sudo -n chown -R rustyhistorian:rustyhistorian "$restored"
printf 'ExecStart=\nExecStart=%s serve %s %s/server.json\nReadWritePaths=%s\n' "$binary" "$restored" "$conf" "$restored" |
    sudo -n tee -a "$drop/lab.conf" >/dev/null
sudo -n systemctl daemon-reload
sudo -n systemctl start "$unit"
check_phase restore
sudo -n systemctl disable --now "$unit"
cmp "$binary" bundle/rustyhistorian
cmp "$service" "bundle/$unit"
sudo -n unlink "$drop/lab.conf"
if [[ -n $deb ]]; then
    sudo -n dpkg --remove rustyhistorian
    [[ ! -e $binary && ! -e $service ]]
else
    sudo -n unlink "$service"
    sudo -n unlink "$binary"
fi
sudo -n systemctl daemon-reload
[[ $(systemctl show -p LoadState --value "$unit") == not-found ]]
for path in "$state/wal/commits.rhi" "$restored/wal/commits.rhi" "$conf/server.key" "$backup/backup-installed"; do
    sudo -n test -e "$path"
done
echo 'Package install, systemd, restart, backup restore and service removal verified.'
