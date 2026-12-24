#!/bin/sh
# Builds SExplorer and installs it for the current user. --remove takes it away again.
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
bin="$HOME/.local/bin/sexplorer"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
apps="$data/applications"
icons="$data/icons/hicolor/scalable/apps"

if [ "${1:-}" = "--remove" ]; then
    [ -x "$bin" ] && "$bin" --undo-default || true
    rm -f "$bin" "$apps/sexplorer.desktop" "$apps/sexplorer-everything.desktop" \
        "$icons/sexplorer.svg" "$icons/sexplorer-everything.svg"
    echo "SExplorer is removed. Your settings are still in ~/.local/share/SExplorer."
    exit 0
fi

cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
target="${CARGO_TARGET_DIR:-$repo/target}"
(cd "$repo" && CARGO_TARGET_DIR="$target" CARGO_PROFILE_RELEASE_OPT_LEVEL=3 "$cargo" build --release --locked)

mkdir -p "$(dirname "$bin")" "$apps" "$icons"
# A new file, so that a running copy is not disturbed.
install -m 755 "$target/release/SExplorer" "$bin.new"
mv -f "$bin.new" "$bin"
install -m 644 "$repo/tools/linux/sexplorer.svg" "$repo/tools/linux/sexplorer-everything.svg" "$icons/"

cat > "$apps/sexplorer.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=SExplorer
Comment=Browse files the way Windows 11 does
Exec="$bin" %U
Icon=sexplorer
Categories=System;FileTools;FileManager;
MimeType=inode/directory;
StartupWMClass=SExplorer
Actions=everything;

[Desktop Action everything]
Name=Search Everything
Exec="$bin" --everything
EOF

cat > "$apps/sexplorer-everything.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Everything
Comment=Find any file or folder at once
Exec="$bin" --everything
Icon=sexplorer-everything
Categories=System;FileTools;Utility;
Keywords=search;find;files;
StartupWMClass=SExplorer-Everything
EOF
update-desktop-database "$apps" 2>/dev/null || true
echo "Installed. Start it from the menu, or run: $bin"
