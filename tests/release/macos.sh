#!/bin/bash
# Install from the disk image and replace it with the independently distributed ZIP.
set -euo pipefail
test "$(uname)" = Darwin
base=$1
temp=$(mktemp -d)
mounted=0
cleanup() {
    if [[ $mounted == 1 ]]; then hdiutil detach "$temp/volume"; fi
    rm -rf "$temp"
}
trap cleanup EXIT
hdiutil verify "$base.dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$temp/volume" "$base.dmg"
mounted=1
ditto "$temp/volume/TunnelX.app" "$temp/TunnelX.app"
hdiutil detach "$temp/volume"
mounted=0
app="$temp/TunnelX.app"
check() {
    codesign --verify --strict --deep "$app"
    if [[ ${SIGN_RELEASE:-false} == true ]]; then
        xcrun stapler validate "$app"
        spctl --assess --type execute "$app"
    fi
    "$app/Contents/MacOS/tunnelx" --version
    "$app/Contents/MacOS/tunnelxd" --version
    test -x "$app/Contents/Resources/manage-daemon.sh"
    plutil -lint "$app/Contents/Resources/dev.tunnelx.daemon.plist"
}
check
mkdir "$temp/data"
echo 'version = 1' > "$temp/data/config.toml"
printf '[servers]\n[tunnels]\n' >> "$temp/data/config.toml"
shasum -a 256 "$temp/data/config.toml" > "$temp/check"
"$app/Contents/MacOS/tunnelx" config validate "$temp/data/config.toml"
rm -rf "$app"
ditto -x -k "$base.app.zip" "$temp"
check
python3 tests/release/tunnels.py "$app/Contents/MacOS"
rm -rf "$app"
shasum -a 256 -c "$temp/check"
