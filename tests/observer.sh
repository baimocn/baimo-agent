#!/usr/bin/env bash
# Real headless compositor + live private frame socket, synthetic workspace events.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
job=${1:?running workspace ID}
[[ $job =~ ^ws-[a-zA-Z0-9]+$ ]]
socket=$XDG_RUNTIME_DIR/baimo-$job/control/display.sock
test -S "$socket"
assets=$HOME/.local/share/baimo-agent/desktop
state=${XDG_STATE_HOME:-$HOME/.local/state}/baimo-agent/workspaces/$job/state.json
test "$(python -c 'import json,sys; print(json.load(open(sys.argv[1]))["status"])' "$state")" = complete
dir=$(mktemp -d)
export XDG_RUNTIME_DIR="$dir"
export PATH=$assets/usr/bin:$PATH LD_LIBRARY_PATH=$assets/usr/lib
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1
unset WAYLAND_DISPLAY DISPLAY SWAYSOCK
printf 'xwayland disable\noutput * mode 1280x800\n' >"$dir/config"
sway -c "$dir/config" >"$dir/sway-log" 2>&1 &
swaypid=$!
cleanup() {
    if [[ -n ${obs:-} ]]; then kill "$obs" || true; fi
    kill "$swaypid" || true
    wait || true
    rm -rf -- "$dir"
}
trap cleanup EXIT
for i in {1..50}; do
    [[ -S $dir/wayland-1 ]] && break
    sleep .1
done
test -S "$dir/wayland-1"
export WAYLAND_DISPLAY=wayland-1
mkfifo "$dir/pipe"
printf '#!/bin/bash\nexec cat "$XDG_RUNTIME_DIR/pipe"\n' > "$dir/event"
chmod +x "$dir/event"
exec 8<>"$dir/pipe"
GSK_RENDERER=cairo WAYLAND_DEBUG=client GDK_BACKEND=wayland LD_PRELOAD=libgtk4-layer-shell.so.0 \
    python desktop/observe.py "$socket" "$job" "$dir/event" "$state" >"$dir/log" 2>&1 &
obs=$!
for step in 1 2 1a 2a 1b; do
    echo "${step:0:1}" >&8
    sleep 1
    kill -0 "$obs"
    grim "$dir/$step.png"
done
cmp "$dir/1.png" "$dir/1a.png"
cmp "$dir/1.png" "$dir/1b.png"
if cmp -s "$dir/1.png" "$dir/2.png"; then exit 1; fi
cmp "$dir/2.png" "$dir/2a.png"
test "$(grep -c 'get_layer_surface.*baimo-observer' "$dir/log")" = 2
test "$(grep -c 'set_keyboard_interactivity(0)' "$dir/log")" = 2
if grep -q get_toplevel "$dir/log"; then exit 1; fi
echo "PASS 2 layers, no toplevel, no keyboard focus, repeatable frames"
