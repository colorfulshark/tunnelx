#!/usr/bin/env bash
# Boot an isolated Debian guest. Never install anything on the test host.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
docker build -t tunnelx-test-sshd tests/openssh
docker build -t tunnelx-vm-test tests/systemd
docker run --rm --log-driver none tunnelx-vm-test sh -c 'cat /boot/vmlinuz-*' > "$work/kernel"
docker run --rm --log-driver none tunnelx-vm-test sh -c 'cat /boot/initrd.img-*' > "$work/initrd"
guest=$(docker create tunnelx-vm-test)
trap 'docker rm "$guest" >/dev/null || true; rm -rf "$work"' EXIT
dist=${CARGO_TARGET_DIR:-target}/dist
if [[ -n ${TX_NATIVE_PACKAGES:-} ]]; then
    version=$(python3 packaging/release/artifacts.py version)
    name="tunnelx-server-$version-linux-x86_64"
    (cd "$TX_NATIVE_PACKAGES" && sha256sum -c "$name.tar.gz.sha256" "$name.deb.sha256")
    tar -xzf "$TX_NATIVE_PACKAGES/$name.tar.gz" -C "$work"
    cp "$TX_NATIVE_PACKAGES/$name.deb" "$work/$name/server.deb"
    cp "$TX_NATIVE_UPGRADE/$name.deb" "$work/$name/upgrade.deb"
else
    name=tunnelx-linux-x86_64
    (cd "$dist" && sha256sum -c "$name.tar.gz.sha256")
    tar -xzf "$dist/$name.tar.gz" -C "$work"
fi
docker cp "$work/$name" "$guest:/opt/tunnelx"
docker cp tests/systemd/smoke.sh "$guest:/opt/tunnelx/"
docker cp tests/systemd/tunnelx-test.service "$guest:/etc/systemd/system/"
docker export "$guest" | docker run --rm -i --log-driver none --tmpfs /guest:size=512m --tmpfs /out:size=800m tunnelx-vm-test sh -ec '
    tar -x -C /guest
    rm -f /guest/.dockerenv /guest/etc/systemd/system/multi-user.target.wants/ssh.service
    mkdir -p /guest/etc/systemd/system-generators
    ln -s /dev/null /guest/etc/systemd/system-generators/systemd-ssh-generator
    chown -R root:root /guest/opt/tunnelx /guest/etc/systemd/system/tunnelx-test.service
    truncate -s 768M /out/disk
    mkfs.ext4 -q -d /guest /out/disk >&2
    cat /out/disk
' > "$work/disk"
timeout 150 qemu-system-x86_64 -accel kvm -cpu host -smp 2 -m 768 -no-reboot \
    -nodefaults -display none -serial stdio -nic none \
    -kernel "$work/kernel" -initrd "$work/initrd" \
    -drive "file=$work/disk,format=raw,if=virtio" \
    -append 'root=/dev/vda rw noresume console=ttyS0 quiet systemd.unit=tunnelx-test.service tunnelx_disposable_guest' \
    | tee "$work/console"
grep -q TUNNELX_SYSTEMD_PASS "$work/console"
