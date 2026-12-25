#!/usr/bin/env bash
# Run as the desktop user after reviewing existing files at these destinations.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked
cargo build --locked --manifest-path ui/Cargo.toml
dir="$HOME/.local/share/pop-launcher/plugins/baimo"
install -Dm755 target/debug/baimo-agent "$HOME/.local/bin/baimo-agent"
install -Dm755 target/debug/baimo-workspace "$HOME/.local/bin/baimo-workspace"
install -Dm755 ui/target/debug/baimo-overlay "$HOME/.local/bin/baimo-overlay"
install -Dm755 packaging/launcher/baimo-launcher "$dir/baimo-launcher"
install -Dm644 packaging/launcher/plugin.ron "$dir/plugin.ron"
install -Dm644 packaging/baimo-agent.service "$HOME/.config/systemd/user/baimo-agent.service"
systemctl --user daemon-reload
echo 'Configure ~/.config/baimo-agent/env and run systemctl --user restart baimo-agent'
