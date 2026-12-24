#!/bin/sh
set -eu
cd "$(dirname "$0")"
test "$(id -u)" = 0 || { echo "Run as root" >&2; exit 1; }
umask 077
if test -e /usr/lib/systemd/system/tunnelx.service; then
    echo "Remove the native tunnelx-server package before the tar install." >&2
    exit 1
fi
. ./provision.sh
install -d -m 0755 /usr/local/bin /usr/local/lib/systemd/system
install -m 0755 tunnelx tunnelxd /usr/local/bin/
install -m 0644 tunnelx.service /usr/local/lib/systemd/system/
systemctl daemon-reload
echo "Configure /etc/tunnelx/config.toml and credentials before enabling or restarting tunnelx."
