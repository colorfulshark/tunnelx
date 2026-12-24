#!/bin/bash
# Mount the DMG and replace the installed app with its independent ZIP build.
set -euo pipefail
test "$(uname)" = Darwin
base=$1
version=$(python3 packaging/release/artifacts.py version)
platform=${base##*-$version-}
temp=$(mktemp -d)
mounted=0
managed=0
install_dir=$temp
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    [[ ${RUNNER_ENVIRONMENT:-} == github-hosted ]]
    # Register the installed copy under the user's Applications directory, not TMPDIR.
    mkdir -p "$HOME/Applications"
    install_dir=$(mktemp -d "$HOME/Applications/TunnelX-test.XXXXXX")
fi
app="$install_dir/TunnelX.app"
resources="$app/Contents/Resources"
manager="$resources/manage-daemon.sh"
label=dev.tunnelx.daemon
service="gui/$(id -u)/$label"
agent="$HOME/Library/LaunchAgents/$label.plist"
data="$HOME/Library/Application Support/tunnelx"
cleanup() {
    if [[ $managed == 1 ]]; then "$manager" uninstall; fi
    if [[ $mounted == 1 ]]; then hdiutil detach "$temp/volume"; fi
    if [[ "$install_dir" != "$temp" ]]; then rm -rf "$install_dir"; fi
    rm -rf "$temp"
}
trap cleanup EXIT
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    [[ ! -e "$agent" && ! -L "$agent" && ! -e "$data" && ! -L "$data" ]]
    if launchctl print "$service" >/dev/null 2>&1; then
        echo 'Refusing to replace a running LaunchAgent' >&2
        exit 1
    fi
    launchctl print "gui/$(id -u)" >/dev/null
fi
if [[ ${SIGN_RELEASE:-false} == true ]]; then
    codesign --verify --strict "$base.dmg"
    xcrun stapler validate "$base.dmg"
fi
hdiutil verify "$base.dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$temp/volume" "$base.dmg"
mounted=1
ditto "$temp/volume/TunnelX.app" "$app"
hdiutil detach "$temp/volume"
mounted=0
check() {
    codesign --verify --strict --deep "$app"
    if [[ ${SIGN_RELEASE:-false} == true ]]; then
        xcrun stapler validate "$app"
        spctl --assess --type execute "$app"
    fi
    local info="$app/Contents/Info.plist" bin="$app/Contents/MacOS" gui
    gui=$(plutil -extract CFBundleExecutable raw "$info")
    [[ "$gui" != */* && -x "$bin/$gui" ]]
    [[ $(plutil -extract CFBundleIdentifier raw "$info") == dev.tunnelx.desktop ]]
    [[ $(plutil -extract CFBundleShortVersionString raw "$info") == "$version" ]]
    python3 tests/release/native.py "$platform" "$bin/$gui" "$bin/tunnelx" "$bin/tunnelxd"
    [[ $("$bin/tunnelx" --version) == *" $version" ]]
    [[ $("$bin/tunnelxd" --version) == *" $version" ]]
    test -x "$manager"
    plutil -lint "$resources/$label.plist"
}
# Never register a LaunchAgent on a developer's account.
start_agent() {
    local bin="$app/Contents/MacOS" n
    managed=1
    "$manager" install
    # Validate the complete argument vector independently of the tool writing it.
    python3 - "$agent" "$bin/tunnelxd" <<'PYTHON'
from pathlib import Path
import plistlib
import sys

arguments = plistlib.loads(Path(sys.argv[1]).read_bytes())['ProgramArguments']
if arguments != [str(Path(sys.argv[2]).resolve()), '--desktop']:
    raise SystemExit(f'Unexpected LaunchAgent arguments: {arguments!r}')
PYTHON
    for n in {1..60}; do
        if [[ -f "$data/config.toml" ]] && "$bin/tunnelx" --json status 2>/dev/null; then
            "$bin/tunnelx" config validate "$data/config.toml"
            echo 'PASS LaunchAgent startup and default desktop IPC'
            return
        fi
        sleep 0.25
    done
    # On failure replay the installed plist with stderr captured in our private
    # test directory. Never dump the launchd environment or accept a retry as a pass.
    launchctl print "$service" | grep -E 'state =|program =|last exit code|runs =|pid =' >&2 || true
    cp "$agent" "$temp/debug.plist"
    "$manager" uninstall
    plutil -insert StandardErrorPath -string "$temp/daemon.log" "$temp/debug.plist"
    launchctl bootstrap "gui/$(id -u)" "$temp/debug.plist"
    sleep 3
    if [[ -s "$temp/daemon.log" ]]; then head -n 12 "$temp/daemon.log" >&2; fi
    return 1
}
stop_agent() {
    local n
    "$manager" uninstall
    [[ ! -e "$agent" ]]
    for n in {1..40}; do
        if ! launchctl print "$service" >/dev/null 2>&1 && ! "$app/Contents/MacOS/tunnelx" status >/dev/null 2>&1; then
            managed=0
            return
        fi
        sleep 0.25
    done
    return 1
}
check
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    start_agent
    stop_agent
    echo '# keep on upgrade' >> "$data/config.toml"
    shasum -a 256 "$data/config.toml" > "$temp/check"
fi
rm -rf "$app"
ditto -x -k "$base.app.zip" "$install_dir"
check
test_args=("$app/Contents/MacOS")
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    start_agent
    stop_agent
    executable=$(plutil -extract CFBundleExecutable raw "$app/Contents/Info.plist")
    test_args+=(--gui "$app/Contents/MacOS/$executable")
fi
python3 tests/release/tunnels.py "${test_args[@]}"
rm -rf "$app"
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    shasum -a 256 -c "$temp/check"
    echo 'PASS DMG installation, ZIP replacement, removal and configuration preservation'
fi
