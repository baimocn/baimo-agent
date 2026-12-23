"""Run with dbus-run-session -- python3 tests/session.py after cargo build."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
import subprocess
import threading
import time

BIN = "target/debug/baimo-agent"
env = {k: v for k, v in os.environ.items() if not k.startswith(("BAIMO_", "OPENAI_"))}
env.update(OPENAI_API_KEY="ambient-test-value", OPENAI_ORG_ID="ambient-org")


def run(*args, text=""):
    return subprocess.run([BIN, *args], input=text, capture_output=True,
                          env=env, text=True, timeout=8)


@contextmanager
def serve(mode, **config):
    proc = subprocess.Popen([BIN, "serve"], env={**env, **config})
    try:
        for _ in range(100):
            assert proc.poll() is None
            if mode in run("status").stdout:
                break
            time.sleep(0.03)
        else:
            raise AssertionError("service unavailable")
        yield
    finally:
        proc.terminate()
        proc.wait(timeout=5)


class Mock(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        assert self.path == "/v1/chat/completions"
        assert self.headers.get("Authorization") == "Bearer unused"
        assert not self.headers.get("OpenAI-Organization")
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert req["model"] == "mock"
        prompt = req["messages"][0]["content"]
        calls.append(prompt)
        if prompt == "redirect":
            self.send_response(307)
            self.send_header("Location", "/blocked")
            self.end_headers()
        elif prompt == "error":
            self.send_error(400, "private-marker")
        else:
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(dict(
                id="test", model="mock", created=1, object="chat.completion",
                choices=[dict(index=0, finish_reason="stop",
                              message=dict(role="assistant", content="回执"))]
            )).encode())


with serve("Disabled"):
    assert run("ask", "--allow-remote", text="test").returncode
with serve("Remote", BAIMO_BASE_URL="https://example.invalid/v1",
           BAIMO_ALLOW_REMOTE="1", BAIMO_MODEL="mock"):
    assert "AccessDenied" in run("ask", text="test").stderr

calls = []
with HTTPServer(("127.0.0.1", 0), Mock) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with serve("Loopback", BAIMO_BASE_URL=f"http://127.0.0.1:{server.server_port}/v1",
               BAIMO_MODEL="mock"):
        assert run("ask", text=" ").returncode
        assert run("ask", text="x" * 32769).returncode
        assert run("ask", text="你好").stdout.strip() == "回执"
        error = run("ask", text="error")
        assert error.returncode and "private-marker" not in error.stderr
        assert run("ask", text="redirect").returncode
        assert calls == ["你好", "error", "redirect"]
    server.shutdown()
print("session integration OK")
