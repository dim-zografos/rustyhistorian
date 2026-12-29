#!/usr/bin/env bash
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

if [[ $# -lt 1 || $# -gt 3 || ! ${2:-native} =~ ^(native)$ || ! ${3:-full} =~ ^(full|smoke)$ ]]; then
    printf 'Usage: %s <Linux executable> [native] [full|smoke]\n' "$0" >&2
    exit 2
fi
binary=$(realpath -- "$1")
test -x "$binary"
backend=${2:-native}
mode=${3:-full}
if [[ $mode == full && $EUID -ne 0 ]]; then
    printf 'Full ENOSPC requires an isolated Linux lab with mount permission.\n' >&2
    exit 2
fi
lab=$(mktemp -d -- /tmp/rustyhistorian-enospc.XXXXXX)
trap 'rmdir -- "$lab/volume" "$lab"' EXIT
mkdir -- "$lab/volume"

run_fixture() {
    if [[ $mode == smoke ]]; then
        timeout 90 python3 -I - "$binary" "$lab/volume" "$backend" smoke
        return
    fi
    # Limit ENOSPC to a fresh filesystem in an isolated mount namespace.
    timeout 90 unshare --mount --propagation private -- bash -c '
        set -euo pipefail
        trap '\''umount -- "$2"'\'' EXIT
        mount -t tmpfs -o size=16m,mode=0700,noexec,nodev,nosuid tmpfs "$2"
        python3 -I - "$1" "$2" "$3" full
    ' bash "$binary" "$lab/volume" "$backend"
}

run_fixture <<'PY'
import errno
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

binary, volume, backend, mode = sys.argv[1:]
fixture = tempfile.TemporaryDirectory(dir=volume)
state = Path(fixture.name) / "state"
subprocess.run([binary, "init", state], check=True, timeout=30)


def start():
    child = subprocess.Popen([binary, "run", state], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    assert json.loads(child.stdout.readline())["status"] == "ready"
    return child


def send(child, request):
    child.stdin.write(json.dumps(request) + "\n")
    child.stdin.flush()
    return json.loads(child.stdout.readline())


def ok(child, request):
    reply = send(child, request)
    assert reply["status"] == "ok", reply
    return reply["data"]


def batch(first, count):
    events = [
        {
            "tag": 8, "event_id": f"point-{index}",
            "event_time": {"unix_nanos": index, "precision": 9},
            "value": {"type": "text", "value": "synthetic" * 128},
            "quality": {"class": "good"},
        }
        for index in range(first, first + count)
    ]
    return {"op": "ingest", "batch": {"source": 1, "epoch": 1, "events": events}}


child = start()
try:
    assert ok(child, {"op": "measurement_backend"}) == backend
    ok(child, {"op": "register_source", "source": 1, "epoch": 1})
    ok(child, {"op": "register_tag", "tag": {"id": 8, "source": 1, "kind": "text"}})
    original = ok(child, batch(1, 2))
    assert ok(child, {"op": "flush"})["rows"] == 2
    assert ok(child, {"op": "advance_retention", "retained_from_ns": 2}) == 2
    original.extend(ok(child, batch(3, 1)))
    if mode == "full":
        stats = os.statvfs(volume)
        if not os.path.ismount(volume) or stats.f_frsize * stats.f_blocks != 16 * 1024**2:
            raise RuntimeError("The private 16 MiB mount is required")
        filler = Path(fixture.name) / "fill"
        with filler.open("xb", buffering=0) as fill:
            try:
                for _ in range(4097):
                    fill.write(bytes(4096))
            except OSError as error:
                assert error.errno == errno.ENOSPC, error
            else:
                raise RuntimeError("Private filesystem did not reach ENOSPC")
        assert os.statvfs(volume).f_bavail == 0

        archive = send(child, {"op": "flush"})
        assert archive["status"] == "error", archive
        assert archive["data"]["code"] == "disk_full", archive
        retention = send(child, {"op": "reclaim_expired"})
        assert retention["status"] == "error", retention
        assert retention["data"]["code"] == "disk_full", retention
        ingest = send(child, batch(4, 1024))
        assert ingest["status"] == "error", ingest
        assert ingest["data"]["code"] == "disk_full", ingest
        assert ok(child, {"op": "storage_status"})["journal_events"] == 3
        filler.unlink()
        if backend == "native":
            blocked = send(child, batch(4, 1))
            assert blocked["status"] == "error" and blocked["data"]["code"] == "integrity", blocked
    if backend == "native":
        # The writer requires replay after an ambiguous append, even with space available again.
        child.stdin.close()
        assert child.wait(timeout=15) == 0
        child = start()
        assert ok(child, {"op": "storage_status"})["journal_events"] == 3
        assert ok(child, {"op": "event", "source": 1, "epoch": 1, "event_id": "point-4"}) is None
    assert ok(child, {"op": "reclaim_expired"})["expired_rows"] == 1
    assert ok(child, {"op": "collect_retired"}) == 1
    assert ok(child, {"op": "flush"})["rows"] == 1
    child.stdin.close()
    assert child.wait(timeout=15) == 0
finally:
    if child.poll() is None:
        child.kill()
        child.wait()

child = start()
try:
    stale = send(child, batch(1, 3))
    assert stale["status"] == "error" and stale["data"]["code"] == "outside_retention", stale
    assert ok(child, batch(2, 2)) == [{**receipt, "replayed": True} for receipt in original[1:]]
    assert ok(child, {"op": "event", "source": 1, "epoch": 1, "event_id": "point-1"}) is None
    for index in (2, 3):
        row = ok(child, {"op": "event", "source": 1, "epoch": 1, "event_id": f"point-{index}"})
        assert row["position"] == original[index - 1]["position"]
        assert row["event"]["value"]["value"] == "synthetic" * 128
    child.stdin.close()
    assert child.wait(timeout=15) == 0
finally:
    if child.poll() is None:
        child.kill()
        child.wait()

fixture.cleanup()
print(json.dumps({
    "mode": mode,
    "backend": backend,
    "filesystem": "private 16 MiB tmpfs" if mode == "full" else None,
    "errno": "ENOSPC" if mode == "full" else None,
    "archive_result": archive["data"]["code"] if mode == "full" else None,
    "retention_result": retention["data"]["code"] if mode == "full" else None,
    "ingest_result": ingest["data"]["code"] if mode == "full" else None,
    "retained_replays": len(original) - 1,
    "expired_batch": stale["data"]["code"],
}))
PY
