"""Dedicated inner Wayland session. Requires the manager's private mount namespace."""
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import time

os.umask(0o077)
home = Path('/tmp/home')
home.mkdir()
run = Path('/run/session')
run.mkdir(mode=0o700)
os.environ.update(HOME=str(home), XDG_RUNTIME_DIR=str(run), WAYLAND_DISPLAY='wayland-1',
                  DBUS_SESSION_BUS_ADDRESS='unix:path=/run/session/bus', NO_AT_BRIDGE='1')
def wait(fn):
    end = time.monotonic() + 12
    while not fn():
        if time.monotonic() > end:
            raise TimeoutError('inner desktop readiness')
        time.sleep(.05)

def output(*args):
    return sp.check_output(args, timeout=4)

def command(*args):
    assert all(x['success'] for x in json.loads(output('swaymsg', *args)))

def focus():
    def visit(node):
        if node.get('focused'):
            return node.get('pid')
        for child in node.get('nodes', []) + node.get('floating_nodes', []):
            if pid := visit(child):
                return pid
    return visit(json.loads(output('swaymsg', '-t', 'get_tree')))

def probe():
    # Static input test. No host seat, shell prompt or model-supplied command.
    path = Path('/tmp/probe')
    path.unlink(missing_ok=True)
    child = sp.Popen(['foot', '/bin/bash','-c',
        'read -r token; printf %s "$token" >/tmp/result; mv /tmp/result /tmp/probe; sleep 40'])
    try:
        wait(lambda: focus() == child.pid)
        for x, pid in [(250, files.pid), (1000, child.pid)]:
            time.sleep(.4)
            command('seat','seat0','cursor','set',str(x),'350')
            for op in ['press','release']:
                command('seat','seat0','cursor',op,'button1')
            wait(lambda: focus()==pid)
        output('wtype','-s','250','-k','Shift_L','-s','250','-d','25','baimo-input','-k','Return')
        wait(path.exists)
        if path.read_bytes()!=b'baimo-input':
            raise ValueError('keyboard')
        return b'{"keyboard":true,"pointer":true}'
    finally:
        child.terminate()
        child.wait(timeout=4)

bus = sp.Popen(['dbus-daemon','--session','--nofork','--address='+os.environ['DBUS_SESSION_BUS_ADDRESS']])
wait(lambda: (run/'bus').is_socket())
Path('/tmp/sway').write_text('xwayland disable\noutput * mode 1280x800\ndefault_border none\nfocus_follows_mouse no\n')
sway = sp.Popen(['sway','-c','/tmp/sway'])
wait(lambda: (run/'wayland-1').is_socket() and list(run.glob('sway-ipc*.sock')))
os.environ['SWAYSOCK'] = str(next(run.glob('sway-ipc*.sock')))
directories = sorted(p for p in Path('/work').iterdir() if p.is_dir())
files = sp.Popen(['/opt/files','--no-daemon',*directories,'/work'],
                 env=dict(os.environ,BAIMO_FILES_A1='1',RUST_LOG='error'))
server = socket.socket(socket.AF_UNIX)
server.bind('/control/display.sock')
server.listen(4)
server.settimeout(1)
while all(p.poll() is None for p in (sway,bus,files)):
    try:
        conn,_ = server.accept()
    except socket.timeout:
        continue
    with conn:
        conn.settimeout(3)
        try:
            op = conn.recv(32).strip()
            if op == b'frame':
                conn.sendall(output('grim','-t','png','-l','1','-'))
            elif op == b'probe':
                conn.sendall(probe())
        except (OSError, ValueError, TimeoutError, sp.SubprocessError, AssertionError) as e:
            print('display request failed', type(e).__name__, flush=True)
raise SystemExit('inner process exited')
