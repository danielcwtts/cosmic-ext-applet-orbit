#!/bin/sh
# Build and install for the current user (default) or under another prefix:
#   ./install.sh            -> ~/.local
#   sudo ./install.sh /usr  -> system wide
set -e
prefix="${1:-$HOME/.local}"
id=io.github.danielhanzs.CosmicExtAppletOrbit
bin=cosmic-ext-applet-orbit
cd "$(dirname "$0")"
cargo build --release
install -Dm0755 "target/release/$bin" "$prefix/bin/$bin"
mkdir -p "$prefix/share/applications"
sed "s|@bindir@|$prefix/bin|" "data/$id.desktop.in" > "$prefix/share/applications/$id.desktop"
for icon in data/icons/scalable/apps/*.svg; do install -Dm0644 "$icon" "$prefix/share/icons/hicolor/scalable/apps/$(basename "$icon")"; done
install -Dm0644 "data/$id.metainfo.xml" "$prefix/share/metainfo/$id.metainfo.xml"
# COSMIC keeps running the old binary until the panel restarts the applet.
# Stopping it is enough: cosmic-panel respawns it from the new install.
# (pgrep -x can't be used: the name is longer than the 15 characters it sees.)
if pkill -u "${SUDO_USER:-$(id -un)}" -f "^[^ ]*/$bin( |\$)"; then
    echo "Installed and restarted the running applet."
else
    echo "Installed. Add \"Orbit\" in Settings > Desktop > Panel > Applets."
fi
