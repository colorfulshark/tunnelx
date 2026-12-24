# Shared by the tarball and native packages. Caller sets the template directory.
if ! getent passwd tunnelx >/dev/null; then
    useradd --system --user-group --home-dir /var/lib/tunnelx --shell /usr/sbin/nologin tunnelx
fi
if test "$(id -u tunnelx)" = 0 || test "$(id -gn tunnelx)" != tunnelx ||
    ! getent passwd tunnelx | grep -Eq ':/var/lib/tunnelx:/[^:]+/(nologin|false)$'; then
    echo "Existing tunnelx account is not a dedicated service user" >&2
    exit 1
fi
install -d -m 0750 -o root -g tunnelx /etc/tunnelx
if ! test -e /etc/tunnelx/config.toml && ! test -L /etc/tunnelx/config.toml; then
    install -m 0640 -o root -g tunnelx empty.toml /etc/tunnelx/config.toml
fi
