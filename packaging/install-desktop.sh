#!/usr/bin/env bash
# Optional W1.3 runtime. Run as the desktop user. Never replace the user's normal Files.
set -euo pipefail
cd "$(dirname "$0")/.."
files="${1:-../cosmic-files}"
dest="$HOME/.local/share/baimo-agent/desktop"
for tool in grim dbus-daemon bwrap systemd-run; do command -v "$tool" >/dev/null; done
python3 -c "import cairo, gi; gi.require_version('Gtk','4.0'); gi.require_version('Gtk4LayerShell','1.0'); from gi.repository import Gtk4LayerShell, Gtk"
for tool in sway swaymsg foot wtype; do
    if ! command -v "$tool" >/dev/null && ! test -x "$dest/usr/bin/$tool"; then
        echo "Missing $tool" >&2
        exit 1
    fi
done
cargo build --locked --bin baimo-workspace --bin baimo-place
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_OPT_LEVEL=0 cargo build --locked \
    --manifest-path "$files/Cargo.toml" --target-dir "$files/target" \
    --no-default-features --features wayland,desktop,gvfs,rust-embed/debug-embed --bin cosmic-files
install -d -m700 "$dest" "$HOME/.local/bin"
put() {
    install -m755 -s "$1" "$2.new"
    mv -f "$2.new" "$2"
}
put "$files/target/debug/cosmic-files" "$dest/files"
install -m600 desktop/*.py "$dest/"
for tool in baimo-place baimo-workspace; do
    put "target/debug/$tool" "$HOME/.local/bin/$tool"
done
