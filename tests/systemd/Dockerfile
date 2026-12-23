FROM tunnelx-test-sshd
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends linux-image-cloud-amd64 initramfs-tools systemd-sysv e2fsprogs kmod udev && rm -rf /var/lib/apt/lists/* && ls -l /boot
