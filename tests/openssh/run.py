"""End-to-end Linux test. Run via make integration from the repository root."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path
import json
import os
import secrets
import socket
import sys
import subprocess
import tempfile
import time

from network import probe, serve

BIN = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug"


def output(*args, data=None):
    return subprocess.check_output(args, input=data, timeout=30).decode().strip()


def docker(*args, data=None):
    return output("docker", *args, data=data)


def test(root, cid):
    def remote(*args, data=None):
        return docker("exec", "-i", cid, *args, data=data)

    pw, phrase = secrets.token_hex(24), secrets.token_hex(24)
    for name, value in (("password", pw), ("phrase", phrase), ("wrong", secrets.token_hex(24))):
        (root / name).write_text(value)
        (root / name).chmod(0o600)
    remote("chpasswd", data=f"tester:{pw}\n".encode())
    remote("ssh-keygen", "-A")
    host_key = "/etc/ssh/ssh_host_ed25519_key"
    pin = remote("ssh-keygen", "-lf", host_key + ".pub").split()[1]
    keys = b""
    for name, secret in (("plain", ""), ("encrypted", phrase), ("other", "")):
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-f", root / name],
                       input=f"{secret}\n{secret}\n".encode(), stderr=subprocess.PIPE,
                       env=dict(os.environ, SSH_ASKPASS_REQUIRE="never"),
                       start_new_session=True, check=True, timeout=15)
        if name == "encrypted":
            assert subprocess.run(["ssh-keygen", "-y", "-P", "", "-f", root / name],
                                  capture_output=True, timeout=5).returncode != 0
        if name != "other":
            keys += (root / (name + ".pub")).read_bytes()
    remote("tee", "/etc/ssh/test_keys", data=keys)
    remote("chmod", "644", "/etc/ssh/test_keys")
    remote("/usr/sbin/sshd", "-h", host_key, "-o", "AuthorizedKeysFile=/etc/ssh/test_keys",
           "-o", "GatewayPorts=clientspecified", "-o", "MaxStartups=30",
           "-o", "PermitListen=127.0.0.1:19001 127.0.0.1:19002")
    ssh = int(docker("port", cid, "22").split(":")[-1])
    control, config = root / "control.sock", root / "config.toml"

    def cli(*args):
        data = json.loads(output(BIN / "tunnelx", "--socket", control, "--json", *args))
        assert data["api_version"] == 1
        return {item["id"]: item for item in data["tunnels"]}

    def wait(tunnel, state, retries=0):
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            status = cli("status")[tunnel]
            if status["state"] == state and status["retries"] >= retries:
                return status
            assert status["state"] != "Failed", status
            time.sleep(0.08)
        raise AssertionError(status)

    def profile(name, key=None, password="password", fingerprint=pin):
        auth = f'auth="password"\npassword_secret_ref="{password}"'
        if key:
            auth = f'auth="publickey"\nprivate_key_file="{root / key}"'
            if key == "encrypted":
                auth += f'\npassphrase_secret_ref="{password}"'
        trust = f'host_key_sha256="{fingerprint}"' if fingerprint else ""
        return f"""
[servers.{name}]
host="127.0.0.1"
port={ssh}
username="tester"
connect_timeout_secs=8
{trust}
{auth}
"""

    def rule(name, server, kind, port, dest=None, auto=False):
        target = f'destination={{host="127.0.0.1",port={dest}}}' if dest else ""
        return f"""
[tunnels.{name}]
server="{server}"
type="{kind}"
listen={{port={port}}}
auto_start={str(auto).lower()}
{target}
"""

    with ExitStack() as stack:
        echo = stack.enter_context(serve(b"client"))
        sockets = [stack.enter_context(socket.socket()) for _ in range(3)]
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        tcp, socks, busy = (sock.getsockname()[1] for sock in sockets)
        sockets[0].close()
        sockets[1].close()
        sockets[2].listen()
        text = ("version=1\n" + profile("pw") + profile("key", "plain") +
                profile("enc", "encrypted", "phrase") + profile("badpw", password="wrong") +
                profile("badkey", "other") + profile("badphrase", "encrypted", "wrong") +
                profile("unknown", fingerprint=None) + profile("changed", fingerprint="SHA256:" + "A"*43) +
                rule("local", "pw", "local_tcp", tcp, 19000, True) +
                rule("remote", "key", "remote_tcp", 19001, echo.server_address[1]) +
                rule("socks", "enc", "local_socks5", socks) +
                rule("reverse", "pw", "remote_socks5", 19002) +
                rule("conflict", "pw", "local_socks5", busy) +
                rule("denied", "pw", "remote_socks5", 19003))
        errors = {"badpw": "SSH_AUTH_FAILED", "badkey": "SSH_AUTH_FAILED",
                  "badphrase": "SSH_AUTH_FAILED", "unknown": "SSH_HOSTKEY_UNKNOWN",
                  "changed": "SSH_HOSTKEY_MISMATCH"}
        for name in errors:
            text += rule(name, name, "local_socks5", busy)
        errors.update(conflict="LOCAL_PORT_IN_USE", denied="REMOTE_FORWARD_DENIED")
        config.write_text(text)
        assert pw not in text and phrase not in text
        log = stack.enter_context((root / "log").open("w+"))
        cmd = [BIN / "tunnelxd", "--config", config, "--socket", control, "--credentials-dir", root]
        daemon = subprocess.Popen(cmd, stderr=log, env=dict(os.environ, PATH="/nonexistent"))
        try:
            for _ in range(100):
                if control.exists():
                    break
                assert daemon.poll() is None
                time.sleep(0.05)
            assert control.stat().st_mode & 0o777 == 0o600
            assert subprocess.run(cmd, capture_output=True, timeout=4).returncode != 0
            wait("local", "Running")
            if os.environ.get("TUNNELX_GUI_TEST"):
                subprocess.run(["dbus-run-session", "--", "python3", "tests/tray.py"],
                               env=dict(os.environ, TUNNELX_SOCKET=str(control)), check=True, timeout=65)
                wait("local", "Running")
                probe(tcp)
                print("PASS native tray, hide, stop/start, restore and GUI exit with live SSH", flush=True)
            for tunnel in ("remote", "socks", "reverse"):
                cli("tunnel", "start", tunnel)
                wait(tunnel, "Running")
            print("PASS password, public key, encrypted key, pinned host key, IPC lock", flush=True)
            with ThreadPoolExecutor(max_workers=4) as executor:
                list(executor.map(lambda _: probe(tcp), range(8)))
            probe(tcp, size=16384)
            remote("python3", "/network.py", "tcp")
            for address in ("v4", "v6", "dns"):
                probe(socks, address)
            remote("python3", "/network.py", "socks")
            with socket.create_connection(("127.0.0.1", socks), timeout=4) as client:
                client.sendall(bytes([5, 1, 0, 5, 1, 0, 1, 127, 0, 0, 1, 0, 1]))
                with client.makefile("rb") as reader:
                    reply = reader.read(12)
                    assert reply == bytes([5, 0, 5, 1, 0, 1]) + bytes(6), reply
            with socket.create_connection(("127.0.0.1", socks), timeout=12) as client:
                client.sendall(bytes([5]))
                assert not client.recv(1)
            print("PASS both TCP directions, both SOCKS5 modes, IPv4/IPv6/DNS, concurrent and 4 MiB half-close", flush=True)
            for name, error in errors.items():
                cli("tunnel", "start", name)
                failed = wait(name, "Failed")
                assert failed["error"] == error and failed["retries"] == 0, failed
            print("PASS auth errors, unknown/changed host keys, port conflict and PermitListen denial", flush=True)
            with socket.create_connection(("127.0.0.1", tcp), timeout=3) as active:
                cli("tunnel", "stop", "local")
                wait("local", "Stopped")
                try:
                    assert not active.recv(1)
                except ConnectionResetError:
                    pass
            with socket.socket() as check:
                assert check.connect_ex(("127.0.0.1", tcp)) != 0
            cli("tunnel", "restart", "local")
            wait("local", "Running")
            probe(tcp)
            # Kill only the test user's SSH sessions, leaving the SSH listener alive.
            remote("python3", "-c", """import os,pwd,pathlib,signal
uid=pwd.getpwnam('tester').pw_uid
for path in pathlib.Path('/proc').glob('[0-9]*'):
    if path.stat().st_uid==uid:
        os.kill(int(path.name),signal.SIGKILL)
""")
            for name in ("local", "remote", "socks", "reverse"):
                wait(name, "Running", retries=1)
            probe(tcp)
            probe(socks, "dns")
            remote("python3", "/network.py", "tcp")
            remote("python3", "/network.py", "socks")
            stopped = cli("tunnel", "stop-all")
            assert all(item["state"] == "Stopped" for item in stopped.values())
            print("PASS stop, listener cleanup, restart and all four tunnels after SSH disconnection", flush=True)
        finally:
            daemon.terminate()
            try:
                daemon.wait(timeout=6)
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
            log.seek(0)
            logs = log.read()
            assert all(secret not in logs for secret in (pw, phrase, "BEGIN OPENSSH PRIVATE KEY"))
            if daemon.returncode != 0 or sys.exc_info()[0]:
                print(logs[-4000:])
        assert daemon.returncode == 0 and not control.exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        container = docker("run", "-d", "-p", "127.0.0.1::22", "tunnelx-test-sshd",
                           "python3", "/network.py", "serve")
        try:
            test(Path(tmp), container)
        finally:
            docker("rm", "-f", container)
