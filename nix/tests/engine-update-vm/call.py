"""One controller request. Never resubmit a request after losing an answer."""
import json
import socket
import sys

sock = socket.socket(socket.AF_UNIX)
sock.settimeout(45)
sock.connect("/run/daedalus-controller/api.sock")
lines = sock.makefile("rb")


def call(seq, method, params):
    req = {"id": seq, "m": method, "p": params}
    sock.sendall(json.dumps(req).encode() + b"\n")
    ans = json.loads(lines.readline())
    assert ans.get("id") == seq and "ok" in ans, ans.get("err", {})
    return ans["ok"]


call(1, "hello", {"api": 1, "client": "vm-proof/1"})
action = sys.argv[1]
if action == "seed":
    gen = call(2, "updates.handoff", {"step": "begin_store"})["generation"]
    for seq, step in enumerate(["import", "transfer"], start=3):
        result = call(seq, "updates.handoff", {"step": step, "generation": gen, "queue": "[]", "actor": "fixture"})
    assert result["owner"] == "rust" and not result["paused"]
elif action == "start":
    result = call(2, "root.run", {"verb": "engine-update", "detach": True,
                                  "payload": json.dumps({"actor": "fixture"})})
    print(result["run"])
elif action == "runs":
    rows = call(2, "updates.runs", {})["runs"]
    print(json.dumps([{"id": r["id"], "state": r["state"], "operation": r["operation"]} for r in rows]))
else:
    raise ValueError(action)
