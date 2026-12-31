#!/usr/bin/env bash
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

# Native Ubuntu 24.04 amd64, from repository root. Packaging never installs or starts services.
set -euo pipefail
export LC_ALL=C
test "$(uname -s)" = Linux && test "$(dpkg --print-architecture)" = amd64 || exit 1
portable_only=0
if [[ ${1:-} == --portable-only ]]; then portable_only=1; shift; fi
contact=${RUSTYHISTORIAN_DEB_EMAIL:-}
if (( ! portable_only )) && { ! [[ "$contact" =~ ^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9-]+(\.[a-zA-Z0-9-]+)+$ ]] || [[ "$contact" == *.invalid ]]; }; then
    echo "Supply an approved public maintainer address in RUSTYHISTORIAN_DEB_EMAIL." >&2
    exit 1
fi
binary=${1:-target/release/rustyhistorian}
out=${2:-dist/linux}
base=rustyhistorian-1.0.0-rc.2-linux-x86_64
deb=rustyhistorian_1.0.0-rc.2_amd64.deb
mkdir -p "$(dirname "$out")"
mkdir "$out" "$out.stage" "$out.portable"
out=$(realpath "$out")
stage="$out.stage"
portable="$out.portable"
docs="$stage/usr/share/doc/rustyhistorian"
install -D -m 755 desktop/target/release/rustyhistorian-admin "$stage/usr/bin/rustyhistorian-admin"
install -D -m 755 "$binary" "$stage/usr/bin/rustyhistorian"
install -D -m 644 deployment/linux/rustyhistorian.service "$stage/usr/lib/systemd/system/rustyhistorian.service"
install -D -m 755 installers/linux/rustyhistorian-setup "$stage/usr/sbin/rustyhistorian-setup"
install -D -m 644 installers/linux/rustyhistorian.desktop "$stage/usr/share/applications/rustyhistorian.desktop"
install -D -m 644 assets/brand/mark.svg "$stage/usr/share/icons/hicolor/scalable/apps/rustyhistorian.svg"
install -d "$docs" "$stage/DEBIAN"
install -m 644 LICENSE CHANGELOG.md docs/release/INSTALL.md docs/openapi.json "$docs/"
node scripts/release-inventory.mjs "$docs"
if (( ! portable_only )); then
{ printf 'Maintainer: Dimitrios Zografos <%s>\n' "$contact"; cat installers/linux/control; } > "$stage/DEBIAN/control"
chmod 644 "$stage/DEBIAN/control"
install -m 755 installers/linux/postinst installers/linux/prerm installers/linux/postrm "$stage/DEBIAN/"
fi
cat "$docs/NOTICE" "$docs/LICENSE" > "$docs/copyright"
cat "$docs/THIRD-PARTY-LICENSES.txt" >> "$docs/copyright"
cp "$stage/usr/bin/rustyhistorian-admin" "$stage/usr/bin/rustyhistorian" "$stage/usr/lib/systemd/system/rustyhistorian.service" "$docs/"* "$portable/"
cp "$portable/"* "$out/"
tar --sort=name --numeric-owner --owner=0 --group=0 --mtime="@${SOURCE_DATE_EPOCH:-0}" -C "$portable" -czf "$out/$base.tar.gz" .
if (( ! portable_only )); then
dpkg-deb --root-owner-group --build "$stage" "$out/$deb"
dpkg-deb --info "$out/$deb"
test "$(dpkg-deb -f "$out/$deb" Maintainer)" = "Dimitrios Zografos <$contact>"
dpkg-deb --extract "$out/$deb" "$out.debcheck"
diff -r "$stage/usr" "$out.debcheck/usr"
fi
mkdir "$out.tarcheck"
tar -xzf "$out/$base.tar.gz" -C "$out.tarcheck"
diff -r "$portable" "$out.tarcheck"
(cd "$out" && sha256sum -- * > SHA256SUMS && sha256sum -c SHA256SUMS)
