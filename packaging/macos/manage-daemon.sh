#!/bin/sh
# Run after copying the application to its permanent location.
set -eu
resources=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
bin=$(dirname "$resources")/MacOS/tunnelxd
label=dev.tunnelx.daemon
domain=gui/$(id -u)
agent=$HOME/Library/LaunchAgents/$label.plist
stop() {
    if launchctl print "$domain/$label" >/dev/null 2>&1; then
        launchctl bootout "$domain/$label"
    fi
}
case "${1:-}" in
    install)
        case "$bin" in /Volumes/*) echo "Copy TunnelX.app to Applications first." >&2; exit 1;; esac
        test -x "$bin"
        mkdir -p "$HOME/Library/LaunchAgents"
        tmp=$(mktemp "$agent.XXXXXX")
        trap 'rm -f "$tmp"' EXIT
        cp "$resources/$label.plist" "$tmp"
        # Indexed -replace can leave the old program in the launchd argument list.
        plutil -remove ProgramArguments.0 "$tmp"
        plutil -insert ProgramArguments.0 -string "$bin" "$tmp"
        test "$(plutil -extract ProgramArguments raw "$tmp")" = 2
        test "$(plutil -extract ProgramArguments.0 raw "$tmp")" = "$bin"
        test "$(plutil -extract ProgramArguments.1 raw "$tmp")" = --desktop
        plutil -lint "$tmp"
        stop
        mv -f "$tmp" "$agent"
        launchctl bootstrap "$domain" "$agent"
        ;;
    uninstall)
        stop
        rm -f "$agent"
        ;;
    *) echo "Usage: $0 install|uninstall" >&2; exit 2;;
esac
