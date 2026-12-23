#!/bin/sh
# Run an isolated copy under the current user's systemd manager, without enabling it.
set -eu
root=$(mktemp -d)
name="tunnelx-desktop-test-$$.service"
bin=$(realpath "${CARGO_TARGET_DIR:-target}/debug")
cleanup() {
    systemctl --user stop "$name" >/dev/null 2>&1 || true
    rm -rf "$root"
}
trap cleanup EXIT
systemd-run --user --collect --unit="$name" --property=Type=exec --property=UMask=0077 \
    --property=Restart=on-failure --property=RestartSec=5s \
    --setenv="XDG_CONFIG_HOME=$root" --setenv="XDG_RUNTIME_DIR=$root" \
    "$bin/tunnelxd" --desktop
for _ in $(seq 1 50); do
    if test -S "$root/tunnelx/control.sock"; then break; fi
    sleep 0.1
done
test -s "$root/tunnelx/config.toml"
XDG_RUNTIME_DIR="$root" "$bin/tunnelx" status --json
systemctl --user stop "$name"
test ! -e "$root/tunnelx/control.sock"
