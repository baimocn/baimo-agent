"""Check the installed protocol shape without launching a window or model."""
import json
import subprocess

commands = [{"Search": "ai 测试内容"}, "Close", {"Activate": 0},
            {"Search": "air"}, {"Search": "AI"}, "Exit"]
result = subprocess.run(["packaging/launcher/baimo-launcher"], check=True,
                        input="".join(json.dumps(c) + "\n" for c in commands),
                        text=True, capture_output=True, timeout=5)
first, done, ignored, second, end = map(json.loads, result.stdout.splitlines())
assert done == ignored == end == "Finished"
assert first["Append"]["id"] == second["Append"]["id"] == 0
assert "测试内容" not in str(first)
print("launcher protocol OK")
