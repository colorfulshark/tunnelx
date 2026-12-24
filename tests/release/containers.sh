#!/usr/bin/env bash
# Package-manager installation runs only inside disposable, unprivileged Docker containers.
set -euo pipefail
dir=$(realpath "$1")
update=$(realpath "$2")
for format in deb rpm; do
    image=debian:13-slim
    if [[ $format == rpm ]]; then image=fedora:43; fi
    docker run --rm -i --tmpfs /var/lib/apt/lists --tmpfs /var/cache/apt --tmpfs /var/cache/libdnf5 \
        -v "$dir:/release:ro" -v "$update:/upgrade:ro" "$image" bash -es -- "$format" <<'GUEST'
set -eu
format=$1
if [ "$format" = deb ]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
fi
for edition in server desktop; do
    name="tunnelx-$edition"
    if [ "$format" = deb ]; then
        apt-get -y --no-install-recommends install /release/"$name"-*-"$(uname -m)".deb
    else
        dnf -y --setopt=install_weak_deps=False install /release/"$name"-*-"$(uname -m)".rpm
    fi
    if [ "$edition" = server ]; then
        test "$(stat -c '%a:%U:%G' /etc/tunnelx/config.toml)" = 640:root:tunnelx
        test "$(id -u tunnelx)" -ne 0
        test ! -e /usr/bin/tunnelx-gui
        config=/etc/tunnelx/config.toml
    else
        test -x /usr/bin/tunnelx-gui
        ldd /usr/bin/tunnelx-gui >/tmp/dependencies
        if grep 'not found' /tmp/dependencies; then exit 1; fi
        mkdir -p /root/.config/tunnelx
        config=/root/.config/tunnelx/config.toml
    fi
    echo '# retain on upgrade and removal' >>"$config"
    sha256sum "$config" >/tmp/config.sha256
    if [ "$format" = deb ]; then
        dpkg -i /upgrade/"$name"-*-"$(uname -m)".deb
        dpkg-query -W -f='${Version}\n' "$name" | grep -- '-2$'
    else
        rpm -U /upgrade/"$name"-*-"$(uname -m)".rpm
        test "$(rpm -q --qf '%{RELEASE}' "$name")" = 2
    fi
    tunnelx --version
    tunnelxd --version
    if [ "$format" = deb ]; then dpkg -r "$name"; else rpm -e "$name"; fi
    test ! -e /usr/bin/tunnelxd
    test ! -e /usr/bin/tunnelx-gui
    sha256sum -c /tmp/config.sha256
    echo "PASS $name $format installation, upgrade and removal"
done
GUEST
done
