"""The Update button's request, as the browser sends it, to the controller's web
socket. Never resubmit a request after losing an answer."""
import json
import os
import socket
import sqlite3
import sys
import uuid

if sys.argv[1] == "observe":
    db = sqlite3.connect("file:/var/lib/engine-vm/core.sqlite?mode=ro", uri=True)
    row, = db.execute(
        "SELECT state FROM runs JOIN update_runs ON run=id "
        "WHERE family='updates' AND operation='engine-update' AND unit=?",
        (sys.argv[2],),
    )
    print(row[0])
    sys.exit(0)

assert sys.argv[1] == "start", sys.argv
host = "controller.example.org"
operation = "engine.update"
body = json.dumps({
    "id": operation,
    "version": 1,
    "revision": os.environ["VM_WEB_REVISION"],
    "requestId": str(uuid.uuid4()),
    "input": None,
}).encode()
# session.rs seeds the owner under this cookie.
head = (
    f"POST /operations/{operation} HTTP/1.1\r\nHost: {host}\r\nOrigin: https://{host}\r\n"
    f"Cookie: __Host-daedalus-access={'A' * 43}\r\nContent-Type: application/json\r\n"
    f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n"
)
sock = socket.socket(socket.AF_UNIX)
sock.settimeout(45)
sock.connect("/run/daedalus-controller/web.sock")
sock.sendall(head.encode() + body)
answer = b"".join(iter(lambda: sock.recv(65536), b""))
status, _, rest = answer.partition(b"\r\n")
assert b" 200 " in status + b" ", answer
print(json.loads(rest.partition(b"\r\n\r\n")[2])["value"]["id"])
