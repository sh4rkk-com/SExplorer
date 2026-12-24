#!/bin/sh
# Builds SExplorer.app and puts it in /Applications. --make-default also makes it the app
# that opens folders; --remove gives that back and takes the app away again.
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
app="/Applications/SExplorer.app"
id="io.github.analator420-eng.SExplorer"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister

if [ "${1:-}" = "--remove" ]; then
    [ -x "$app/Contents/MacOS/SExplorer" ] && "$app/Contents/MacOS/SExplorer" --undo-default || true
    "$lsregister" -u "$app" 2>/dev/null || true
    rm -rf "$app"
    echo "SExplorer is removed. Your settings are still in ~/Library/Application Support."
    exit 0
fi

cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
target="${CARGO_TARGET_DIR:-$repo/target}"
(cd "$repo" && CARGO_TARGET_DIR="$target" CARGO_PROFILE_RELEASE_OPT_LEVEL=3 "$cargo" build --release --locked)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -n 1)

# Built beside the old one and swapped in, so that a running copy is not disturbed.
new="$app.new"
rm -rf "$new"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Resources"
install -m 755 "$target/release/SExplorer" "$new/Contents/MacOS/SExplorer"
# The icon is the folder SExplorer draws, at every size macOS asks for.
icons=$(mktemp -d)
"$target/release/SExplorer" --app-icon="$icons/icon.png"
mkdir "$icons/SExplorer.iconset"
for size in 16 32 128 256 512; do
    sips -z $size $size "$icons/icon.png" --out "$icons/SExplorer.iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z $double $double "$icons/icon.png" --out "$icons/SExplorer.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons/SExplorer.iconset" -o "$new/Contents/Resources/SExplorer.icns"
rm -rf "$icons"

cat > "$new/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>SExplorer</string>
    <key>CFBundleDisplayName</key><string>SExplorer</string>
    <key>CFBundleIdentifier</key><string>$id</string>
    <key>CFBundleExecutable</key><string>SExplorer</string>
    <key>CFBundleIconFile</key><string>SExplorer</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Folder</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array><string>public.folder</string><string>public.directory</string></array>
        </dict>
    </array>
</dict>
</plist>
EOF

# Signed for this Mac only, so that macOS lets it start.
codesign --force --sign - "$new" >/dev/null 2>&1 || true
rm -rf "$app"
mv "$new" "$app"
"$lsregister" -f "$app"

if [ "${1:-}" = "--make-default" ]; then
    "$app/Contents/MacOS/SExplorer" --make-default
fi
echo "SExplorer is in /Applications."
