"""Offline integration. Run under dbus-run-session after cargo build --locked."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json
import os
import subprocess as sp
import tempfile
import threading
import time

bin_dir = Path("target/debug").resolve()
agent = bin_dir / "baimo-agent"
manager = bin_dir / "baimo-workspace"
env = {k: v for k, v in os.environ.items() if not k.startswith(("BAIMO_", "OPENAI_"))}
calls = []
waiting = threading.Event()
test = """import unittest,os
from pathlib import Path
class Check(unittest.TestCase):
    def test_scope(self):
        self.assertFalse(Path('/home').exists())
        self.assertFalse(Path('/work/private').exists())
        self.assertNotIn('DBUS_SESSION_BUS_ADDRESS',os.environ)
        self.assertNotIn('BAIMO_API_KEY',os.environ)
        self.assertEqual(Path('hello').read_text(), 'candidate')
        with self.assertRaises(OSError):
            Path('hello').write_text('side effect')
"""
actions = [
    None,
    dict(tool="plan", steps=["update hello"]),
    dict(tool="shell", command="true"),
    dict(tool="read", path="private"),
    dict(tool="write", path="readonly", text="bad"),
    dict(tool="write", path="../oops", text="bad"),
    dict(tool="finish", summary="premature"),
    dict(tool="read", path="hello"),
    dict(tool="replace", path="hello", old="base", new="candidate"),
    dict(tool="write", path="tests/test_scope.py", text=test),
    dict(tool="test"),
    dict(tool="write", path="tests/test_scope.py", text=test+"\n"),
    dict(tool="finish", summary="stale tests"),
    dict(tool="test"),
    dict(tool="finish", summary="done"),
]


class Mock(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert req["stream"] and req["model"] == "mock"
        prompt = req["messages"][0]["content"]
        calls.append(prompt)
        action = actions[len(calls)-1]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        if action is None:
            waiting.set()
            self.connection.settimeout(6)
            self.connection.recv(1)
            return
        chunk = dict(id="x", model="mock", created=1, object="chat.completion.chunk",
                     choices=[dict(index=0, delta=dict(content=json.dumps(action)),
                                   finish_reason="stop")])
        self.wfile.write(("data: "+json.dumps(chunk)+"\n\ndata: [DONE]\n\n").encode())


def cli(*args, ok=True, text=""):
    out = sp.run([manager, *args], env=env, input=text, text=True,
                 capture_output=True, timeout=45)
    assert (out.returncode == 0) == ok, (args, out.stdout, out.stderr)
    return out.stdout.strip()


def exercise(root, target):
    repo = root / "repo"
    repo.mkdir()

    def git(*args):
        sp.run(["git", *args], cwd=repo, check=True, env=env)

    git("init", "-q")
    (repo / "hello").write_text("base")
    (repo / "readonly").write_text("fixed")
    (repo / "private").write_text("private-marker")
    (repo / "link").symlink_to("private")
    git("add", ".")
    git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
        "-c", "commit.gpgsign=false", "commit", "-qm", "base")
    (repo / "hello").write_text("user-dirty")
    for path in ("link", "../hello", ".git/config", "/etc/passwd"):
        cli("create", repo, "--edit", path, text="x", ok=False)
    cli("create", repo, "--edit", "hello", "--new", "link/child", text="x", ok=False)
    wid = cli("create", repo, "--read", "readonly", "--edit", "hello",
              "--new", "tests/test_scope.py", text="test task")
    run = ["run", wid, "--target", target, "--allow-remote"]
    cli("deliver", wid, ok=False)
    cli(*run[:-1], ok=False)
    cli("run", wid, "--target", "different", "--allow-remote", ok=False)
    assert not calls
    with sp.Popen([manager, *run], env=env) as proc:
        assert waiting.wait(6)
        cli(*run, ok=False)
        cli("stop", wid)
        assert proc.wait(timeout=5) == 0
    assert json.loads(cli("status", wid))["status"] == "paused"
    cli(*run, "--steps", "6")
    state = json.loads(cli("status", wid))
    assert state["status"] == "paused" and len(state["actions"]) == 4, state
    assert all(a.startswith("denied:") for a in state["actions"][-3:])
    cli(*run)
    state = json.loads(cli("status", wid))
    assert state["status"] == "complete", state
    assert sum(a.startswith("denied") for a in state["actions"]) == 6
    assert state["actions"].count("test passed=true") == 2
    assert len(calls) == len(actions)
    assert all("private-marker" not in p and "user-dirty" not in p for p in calls)
    assert "+candidate" in cli("diff", wid)
    delivery = Path(cli("deliver", wid))
    cli("deliver", wid, ok=False)
    assert (delivery / "candidate/hello").read_text() == "candidate"
    assert (delivery / "candidate/readonly").read_text() == "fixed"
    assert (repo / "hello").read_text() == "user-dirty"
    assert not (repo / "tests").exists()
    cli("archive", wid)
    assert wid not in cli("list")
    print("workspace integration OK")


with tempfile.TemporaryDirectory() as folder, ThreadingHTTPServer(("127.0.0.1", 0), Mock) as server:
    root = Path(folder)
    env.update(XDG_STATE_HOME=str(root / "state"), BAIMO_CLOUD_GATEWAY="1",
               BAIMO_MODEL="mock", BAIMO_BASE_URL=f"http://127.0.0.1:{server.server_port}/v1")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    proc = sp.Popen([agent, "serve"], env=env)
    try:
        for _ in range(80):
            if sp.run([agent, "status"], capture_output=True, env=env).returncode == 0:
                break
            time.sleep(.04)
        exercise(root, cli("destination"))
    finally:
        proc.terminate()
        proc.wait(timeout=5)
        server.shutdown()
