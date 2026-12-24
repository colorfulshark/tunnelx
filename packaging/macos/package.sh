#!/bin/bash
# Build a native Tauri application and sign nested executables before its outer bundle.
set -euo pipefail
test "$(uname)" = Darwin
case "$(uname -m)" in
    arm64) arch=aarch64 ;;
    x86_64) arch=x86_64 ;;
    *) exit 1 ;;
esac
rustc -vV | grep -Fx "host: $arch-apple-darwin"
case "${1:-}" in
    '') packaging/macos/build.sh ;;
    --skip-build) ;;
    *) echo 'Usage: package.sh [--skip-build]' >&2; exit 2 ;;
esac
version=$(python3 packaging/release/artifacts.py version)
dist="$PWD/target/dist/release"
base="$dist/tunnelx-desktop-$version-macos-$arch"
mkdir -p "$dist"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/image"
app="$work/image/TunnelX.app"
ditto apps/desktop/src-tauri/target/release/bundle/macos/TunnelX.app "$app"
install -m755 target/release/tunnelx target/release/tunnelxd "$app/Contents/MacOS/"
mkdir -p "$app/Contents/Resources"
install -m755 packaging/macos/manage-daemon.sh "$app/Contents/Resources/"
install -m644 packaging/desktop/dev.tunnelx.daemon.plist apps/desktop/public/OFL.txt "$app/Contents/Resources/"
gui=$(plutil -extract CFBundleExecutable raw "$app/Contents/Info.plist")
python3 tests/release/native.py "macos-$arch" "$app/Contents/MacOS/$gui" "$app/Contents/MacOS/tunnelx" "$app/Contents/MacOS/tunnelxd"
identity=-
flags=(--timestamp=none)
if [[ ${SIGN_RELEASE:-false} == true ]]; then
    identity=${MACOS_IDENTITY:?Developer ID Application identity required}
    [[ "$identity" = "Developer ID Application: "* ]]
    flags=(--options runtime --timestamp)
    : "${NOTARY_KEY_ID:?}" "${NOTARY_ISSUER:?}" "${NOTARY_KEY_BASE64:?}"
    (umask 077; printf %s "$NOTARY_KEY_BASE64" | base64 -D >"$work/notary.p8")
    unset NOTARY_KEY_BASE64
fi
notarize() {
    xcrun notarytool submit "$1" --key "$work/notary.p8" --key-id "$NOTARY_KEY_ID" \
        --issuer "$NOTARY_ISSUER" --wait --output-format json > "$work/notary.json"
    python3 -c 'import json,sys; sys.exit(0 if json.load(open(sys.argv[1]))["status"]=="Accepted" else "Notarization failed")' "$work/notary.json"
    xcrun stapler staple "$2"
    xcrun stapler validate "$2"
}
for bin in tunnelx tunnelxd; do
    codesign --force --sign "$identity" "${flags[@]}" "$app/Contents/MacOS/$bin"
done
codesign --force --sign "$identity" "${flags[@]}" "$app"
codesign --verify --deep --strict "$app"
if [[ $identity != - ]]; then
    ditto -c -k --keepParent "$app" "$work/submit.zip"
    notarize "$work/submit.zip" "$app"
fi
ditto -c -k --keepParent "$app" "$base.app.zip"
ln -s /Applications "$work/image/Applications"
hdiutil create -ov -volname TunnelX -srcfolder "$work/image" -format UDZO "$base.dmg"
if [[ $identity != - ]]; then
    codesign --force --timestamp --sign "$identity" "$base.dmg"
    notarize "$base.dmg" "$base.dmg"
    rm -f "$work/notary.p8"
fi
python3 packaging/release/artifacts.py checksums --platform "macos-$arch" "$dist"
tests/release/macos.sh "$base"
