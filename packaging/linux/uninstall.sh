#!/bin/sh
set -eu
test "$(id -u)" = 0 || { echo "Run as root" >&2; exit 1; }
unit=/usr/local/lib/systemd/system/tunnelx.service
if test -f "$unit"; then
    systemctl disable --now tunnelx.service
    rm -f "$unit"
    systemctl daemon-reload
fi
rm -f /usr/local/bin/tunnelx /usr/local/bin/tunnelxd
echo "Kept the tunnelx user, configuration, service overrides, credentials and state."
