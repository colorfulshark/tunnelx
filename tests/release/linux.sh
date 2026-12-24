#!/usr/bin/env bash
# Validate the actual payloads without root, FUSE or host installation.
set -euo pipefail
folder=$(realpath "$1")
arch=${2:-$(uname -m)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
version=$(python3 packaging/release/artifacts.py version)
runner=()
if [[ $arch != "$(uname -m)" ]]; then
    runner=("qemu-${arch}" -L "${QEMU_LD_PREFIX:-/usr/$arch-linux-gnu}")
fi
check() {
    local path=$1 package
    for executable in tunnelx tunnelxd; do
        if [[ $executable == tunnelx ]]; then package=tunnelx-cli; else package=tunnelx-daemon; fi
        "${runner[@]}" "$path/$executable" --version | grep -Fx "$package $version"
    done
}
for edition in server desktop; do
    prefix="tunnelx-$edition-$version-linux-$arch"
    if [[ $edition == desktop && ${SERVER_ONLY:-0} == 1 ]]; then continue; fi
    for file in "$folder/$prefix".*.sha256; do (cd "$folder" && sha256sum -c "$(basename "$file")"); done
    dpkg-deb -x "$folder/$prefix.deb" "$work/$edition-deb"
    mkdir "$work/$edition-rpm"
    (cd "$work/$edition-rpm" && rpm2cpio "$folder/$prefix.rpm" | cpio -idm --quiet)
    for format in rpm deb; do
        root="$work/$edition-$format/usr"
        check "$root/bin"
        if [[ $edition == server ]]; then
            test ! -e "$root/bin/tunnelx-gui"
            grep -q '^User=tunnelx$' "$root/lib/systemd/system/tunnelx.service"
            if readelf -d "$root/bin/tunnelxd" | grep -Ei 'dbus|gtk|webkit'; then exit 1; fi
        else
            test -x "$root/bin/tunnelx-gui"
            grep -q '^ExecStart=/usr/bin/tunnelxd --desktop$' "$root/lib/systemd/user/tunnelxd.service"
            test -s "$root/share/applications/dev.tunnelx.desktop"
        fi
    done
    if [[ $edition == server ]]; then
        tar xzf "$folder/$prefix.tar.gz" -C "$work"
        check "$work/$prefix"
        "${runner[@]}" "$work/$prefix/tunnelx" config validate "$work/$prefix/example.toml"
    else
        (cd "$work" && "${runner[@]}" "$folder/$prefix.AppImage" --appimage-extract >/dev/null)
        check "$work/squashfs-root/usr/bin"
        if [[ $arch == "$(uname -m)" ]]; then
            "$work/squashfs-root/AppRun" --cli --version | grep -Fx "tunnelx-cli $version"
            "$work/squashfs-root/AppRun" --daemon --version | grep -Fx "tunnelx-daemon $version"
        fi
        test -x "$work/squashfs-root/usr/bin/tunnelx-gui"
    fi
done
