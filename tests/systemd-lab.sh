#!/usr/bin/env bash
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

if [[ $# -ne 1 ]]; then
    printf 'Usage: %s <Linux rustyhistorian executable>\n' "$0" >&2
    exit 2
fi

binary=$(realpath -- "$1")
test -x "$binary"
umask 077
lab=$(mktemp -d "${TMPDIR:-/tmp}/rustyhistorian-systemd.XXXXXX")
unit="rustyhistorian-lab-${lab##*.}.service"
started=0
printf 'Synthetic results: %s\n' "$lab"

clean_up() {
    if (( started )); then
        systemctl --user stop "$unit" >/dev/null 2>&1 || true
        systemctl --user reset-failed "$unit" >/dev/null 2>&1 || true
    fi
    rm -f -- "$lab/ca.key" "$lab/server.key" "$lab/collector.key" "$lab/reader.key" "$lab/operator.key"
}
trap clean_up EXIT

cd "$lab"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -noenc -days 2 \
    -keyout ca.key -out ca.pem -subj '/CN=RustyHistorian isolated test CA' \
    -addext 'basicConstraints=critical,CA:TRUE' -addext 'keyUsage=critical,keyCertSign,cRLSign' \
    >certificates.log 2>&1

issue_certificate() {
    local name=$1
    local usage=$2
    {
        printf 'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=%s\n' "$usage"
        if [[ "$usage" == serverAuth ]]; then
            printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\n'
        fi
    } >"$name.extensions"
    openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -noenc \
        -keyout "$name.key" -out "$name.csr" -subj "/CN=$name" >>certificates.log 2>&1
    openssl x509 -req -days 2 -in "$name.csr" -CA ca.pem -CAkey ca.key -CAcreateserial \
        -out "$name.pem" -extfile "$name.extensions" >>certificates.log 2>&1
}

fingerprint() {
    openssl x509 -in "$1.pem" -noout -sha256 -fingerprint |
        cut -d= -f2 | tr -d ':' | tr '[:upper:]' '[:lower:]'
}

issue_certificate server serverAuth
issue_certificate collector clientAuth
issue_certificate reader clientAuth
issue_certificate operator clientAuth

backend=${RUSTYHISTORIAN_LAB_BACKEND:-native}
case "$backend" in
    native) "$binary" init "$lab/state" ;;
    *) printf 'Expected native\n' >&2; exit 2 ;;
esac
cat >server.json <<JSON
{
  "listen":"127.0.0.1:0",
  "server_certificate":"server.pem",
  "server_key":"server.key",
  "client_ca":"ca.pem",
  "clients":[
    {"certificate_sha256":"$(fingerprint collector)","permission":{"role":"collector","source":"1"}},
    {"certificate_sha256":"$(fingerprint reader)","permission":{"role":"reader","tags":["8"]}},
    {"certificate_sha256":"$(fingerprint operator)","permission":{"role":"operator"}}
  ]
}
JSON

"$binary" run "$lab/state" >provision.jsonl <<'JSONL'
{"op":"register_source","source":1,"epoch":1}
{"op":"register_tag","tag":{"id":8,"source":1,"kind":"unsigned"}}
JSONL

cat >batch.json <<'JSON'
{
  "source":"1","epoch":"1",
  "events":[{
    "tag":"8","event_id":"meter-1",
    "event_time":{"unix_nanos":"1234","precision":9,"offset_minutes":-90},
    "value":{"type":"unsigned","value":"18446744073709551615"},
    "quality":{"class":"uncertain","original":{"scheme":"fixture","code":4294967291,"mapping_revision":1}}
  }]
}
JSON
cat >history.json <<'JSON'
{"mode":"raw","tag":"8","range":{"start_ns":"0","end_ns":"2000"},"max_rows":16}
JSON

systemd-run --user --quiet --collect --unit="$unit" --property=Type=notify --property=NotifyAccess=main \
    --property=Restart=on-failure --property=RestartSec=1s --property=TimeoutStartSec=30s \
    --property=TimeoutStopSec=30s --property="StandardOutput=append:$lab/server.log" \
    --property="StandardError=append:$lab/server.log" \
    "$binary" serve "$lab/state" "$lab/server.json"
started=1

address() {
    python3 - "$backend" <<'PY'
import json
import sys

with open("server.log", encoding="utf-8") as log:
    for line in reversed(log.readlines()):
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict) and event.get("status") == "ready":
            assert event["backend"] == sys.argv[1]
            print(event["address"])
            break
    else:
        raise SystemExit("Service did not report a listening address")
PY
}

post_json() {
    local client=$1
    local endpoint=$2
    local request=$3
    local response=$4
    local duration
    local status
    if duration=$(curl -q --noproxy '*' --fail --silent --show-error --max-time 10 \
        --cacert ca.pem --cert "$client.pem" --key "$client.key" \
        -H 'Content-Type: application/json' --data-binary "@$request" \
        --output "$response" --write-out '%{time_total}' "https://$(address)$endpoint"); then
        printf '%s %s %s seconds\n' "$client" "$endpoint" "$duration" >>request-times.log
    else
        status=$?
        printf '%s %s failed after %s seconds\n' "$client" "$endpoint" "$duration" >&2
        return "$status"
    fi
}

capture_status() {
    curl -q --noproxy '*' --fail --silent --show-error --max-time 10 \
        --cacert ca.pem --cert operator.pem --key operator.key \
        --output "$1" "https://$(address)/v2/operations/status"
}

initial_pid=$(systemctl --user show "$unit" -p MainPID --value)
[[ "$initial_pid" -gt 0 ]]
post_json collector /v2/ingest batch.json receipt.json
capture_status write-status.json
systemctl --user kill --kill-whom=main --signal=SIGKILL "$unit"

new_pid=0
for (( attempt=0; attempt<150; attempt++ )); do
    observed_pid=$(systemctl --user show "$unit" -p MainPID --value)
    if [[ "$observed_pid" -gt 0 && "$observed_pid" != "$initial_pid" ]] &&
        systemctl --user is-active --quiet "$unit"; then
        new_pid=$observed_pid
        break
    fi
    sleep 0.1
done
[[ "$new_pid" -gt 0 ]]
post_json collector /v2/ingest batch.json replay.json
post_json reader /v2/history/query history.json retrieved.json
capture_status verify-status.json

systemctl --user stop "$unit"
if systemctl --user is-active --quiet "$unit"; then
    printf 'Unit stayed active after stop\n' >&2
    exit 1
fi
"$binary" run "$lab/state" >reopened.jsonl <<'JSONL'
{"op":"measurement_backend"}
{"op":"event","source":1,"epoch":1,"event_id":"meter-1"}
JSONL

python3 - <<'PY'
import json
from pathlib import Path

def read(name):
    return json.loads(Path(name).read_text(encoding="utf-8"))

backend = "native"
for stage, fresh, replayed in [("write", "1", "0"), ("verify", "0", "1")]:
    snapshot = read(stage + "-status.json")
    assert snapshot["storage"]["backend"] == backend
    assert snapshot["storage"]["live_rows"] == "1"
    if backend == "native":
        assert snapshot["storage"]["native_wal"]["requires_recovery"] is False
    assert snapshot["ingest"]["new_observations"] == fresh
    assert snapshot["ingest"]["replayed_observations"] == replayed

receipt = read("receipt.json")["receipts"][0]
replay = read("replay.json")["receipts"][0]
assert receipt["replayed"] is False
assert replay["replayed"] is True
assert {**receipt, "replayed": True} == replay
[row] = read("retrieved.json")["rows"]
assert row["event"] == read("batch.json")["events"][0]
assert row["position"] == receipt["position"]
assert row["received_ns"] == receipt["received_ns"]
ready, identity, reopened = map(json.loads, Path("reopened.jsonl").read_text(encoding="utf-8").splitlines())
assert ready["status"] == "ready" and identity["data"] == backend
assert reopened["data"]["event"]["value"]["value"] == 2**64 - 1
PY

printf 'systemd notified readiness, restarted PID %s as %s and preserved the receipt.\n' "$initial_pid" "$new_pid"
cat request-times.log
