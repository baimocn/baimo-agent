"""Validate two live, isolated A1 endpoints using their workspace IDs."""
import json
import os
from pathlib import Path
import socket
import sys


def request(task, **payload):
    path = Path(os.environ["XDG_RUNTIME_DIR"]) / ("baimo-" + task) / "control/files.sock"
    with socket.socket(socket.AF_UNIX) as conn:
        conn.settimeout(5)
        conn.connect(str(path))
        conn.sendall((json.dumps({"version": 1, **payload}) + "\n").encode())
        return json.load(conn.makefile("rb"))


first, second = sys.argv[1:]
snapshot = request(first, action="observe")
local = snapshot["views"][0]["view"]
other = request(second, action="observe")["views"][0]["view"]
assert local != other
for action, expected in [
    (dict(action="observe", version=2), "invalid_request"),
    (dict(action="activate", view=other), "stale_view"),
    (dict(action="select", view=local, names=["../outside"]), "invalid_action_or_item"),
    (dict(action="delete", view=local), "invalid_action_or_item"),
    (dict(action="observe", unexpected=True), "invalid_request"),
]:
    assert request(first, **action) == {"error": expected}
    print(action["action"], expected)
assert request(first, action="observe") == snapshot
print("PASS no changes")
