# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

"""Print both versions using the reader certificate. Only the standard library is needed."""
import http.client
import json
import ssl
import sys
from pathlib import Path

certs = Path(sys.argv[1])
port = int(sys.argv[2]) if len(sys.argv) > 2 else 8086
context = ssl.create_default_context(cafile=str(certs / "ca.pem"))
context.minimum_version = ssl.TLSVersion.TLSv1_3
context.load_cert_chain(certs / "reader.pem", certs / "reader.key")
client = http.client.HTTPSConnection("127.0.0.1", port, context=context, timeout=15)
query = {"mode": "compare", "tag": "8", "max_rows": 512,
         "range": {"start_ns": "1735689600000000000", "end_ns": "1735689660000000000"}}
try:
    client.request("POST", "/v2/history/query", json.dumps(query), {"Content-Type": "application/json"})
    response = client.getresponse()
    content = response.read(8 * 1024 * 1024 + 1)
    if response.status != 200 or len(content) > 8 * 1024 * 1024:
        raise RuntimeError(f"History unavailable, HTTP {response.status}")
    result = json.loads(content)
    for version in ("original", "latest"):
        print(version, len(result[version]))
        for row in result[version]:
            event = row["event"]
            print(event["event_time"]["unix_nanos"], event["value"], event["quality"]["class"])
finally:
    client.close()
