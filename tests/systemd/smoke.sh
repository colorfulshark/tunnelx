#!/bin/sh
# This script modifies system users and services. Run only in the disposable VM.
set -eu
grep -qw tunnelx_disposable_guest /proc/cmdline
cd /opt/tunnelx
trap 'journalctl -u tunnelx --no-pager -n 30; systemctl poweroff --no-block' EXIT
./install.sh
systemd-analyze verify tunnelx.service
test "$(id -u tunnelx)" -ne 0
ssh-keygen -A
systemctl start ssh
python3 /network.py serve &
pin=$(ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub | awk '{print $2}')
umask 077
head -c 24 /dev/urandom | base64 >/run/test-password
{ printf 'tester:'; cat /run/test-password; } | chpasswd
systemd-creds encrypt --with-key=host --name=login /run/test-password /etc/tunnelx/login.cred
rm /run/test-password
mkdir -p /etc/systemd/system/tunnelx.service.d
cat >/etc/systemd/system/tunnelx.service.d/credentials.conf <<'UNIT'
[Service]
LoadCredentialEncrypted=login:/etc/tunnelx/login.cred
UNIT
cat >/etc/tunnelx/config.toml <<TOML
version=1
[servers.demo]
host="127.0.0.1"
username="tester"
auth="password"
password_secret_ref="login"
host_key_sha256="$pin"
[tunnels.ssh]
type="local_tcp"
server="demo"
auto_start=true
listen={port=13022}
destination={host="127.0.0.1",port=19000}
TOML
./install.sh
systemctl enable --now tunnelx
cli=/usr/local/bin/tunnelx
check_ready() {
    for i in $(seq 1 40); do
        if test -S /run/tunnelx/control.sock && runuser -u tunnelx -- "$cli" --socket /run/tunnelx/control.sock status | grep Running; then
            python3 -c 'import sys; sys.path.insert(0, "/"); import network; network.probe(13022)' || return 1
            return 0
        fi
        sleep .2
    done
    return 1
}
check_ready
systemctl kill --signal=KILL --kill-whom=main tunnelx
sleep 1
check_ready
./uninstall.sh
./uninstall.sh
test -s /etc/tunnelx/login.cred
grep -q 'servers.demo' /etc/tunnelx/config.toml
test ! -e /usr/local/bin/tunnelxd
test ! -e /run/tunnelx/control.sock
if test -f server.deb; then
    cli=/usr/bin/tunnelx
    sha256sum /etc/tunnelx/config.toml /etc/tunnelx/login.cred >/run/original.sha256
    dpkg -i ./server.deb
    systemctl enable --now tunnelx
    check_ready
    dpkg -i ./upgrade.deb
    systemctl restart tunnelx
    check_ready
    dpkg -r tunnelx-server
    test ! -e /run/tunnelx/control.sock
    test ! -e /usr/bin/tunnelxd
    sha256sum -c /run/original.sha256
    echo TUNNELX_DEB_PASS
fi
echo TUNNELX_SYSTEMD_PASS
