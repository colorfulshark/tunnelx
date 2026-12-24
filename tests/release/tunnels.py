"""Exercise the installed executables against an ephemeral loopback-only SSH server."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import secrets
import socket
import tempfile

import asyncssh


HOST = "127.0.0.1"
MODES = ("local_tcp", "remote_tcp", "local_socks5", "remote_socks5")


async def echo(reader, writer):
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
    finally:
        writer.close()
        await writer.wait_closed()


async def probe(port, socks, target):
    reader, writer = await asyncio.open_connection(HOST, port)
    try:
        if socks:
            writer.write(bytes([5, 1, 0]))
            assert await reader.readexactly(2) == bytes([5, 0])
            writer.write(bytes([5, 1, 0, 1, 127, 0, 0, 1]) + target.to_bytes(2, "big"))
            assert await reader.readexactly(10) == bytes([5, 0, 0, 1]) + bytes(6)
        message = secrets.token_bytes(65536)
        writer.write(message)
        await writer.drain()
        assert await reader.readexactly(len(message)) == message
    finally:
        writer.close()
        await writer.wait_closed()


async def test(binaries, tmp, cycles, gui):
    suffix = ".exe" if os.name == "nt" else ""
    key = asyncssh.generate_private_key("ssh-ed25519")
    client = asyncssh.generate_private_key("ssh-ed25519")
    path = tmp / "key"
    path.write_bytes(client.export_private_key())
    path.chmod(0o600)
    endpoint = "test-" + secrets.token_hex(10) if os.name == "nt" else str(tmp / "ipc")
    server = await asyncio.start_server(echo, HOST, 0)
    target = server.sockets[0].getsockname()[1]
    ports = {}

    class SSH(asyncssh.SSHServer):
        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, public_key):
            return username == "test" and public_key.public_data == client.public_data

        def connection_requested(self, dest_host, dest_port, orig_host, orig_port):
            return (dest_host, dest_port) == (HOST, target)

        def server_requested(self, listen_host, listen_port):
            return listen_host == HOST and listen_port in (ports["remote_tcp"], ports["remote_socks5"])

    async def cli(*args):
        proc = await asyncio.create_subprocess_exec(
            binaries / ("tunnelx" + suffix), "--socket", endpoint, "--json", *args,
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        try:
            data, error = await asyncio.wait_for(proc.communicate(), 10)
        except BaseException:
            if proc.returncode is None:
                proc.kill()
                await proc.wait()
            raise
        if proc.returncode:
            raise RuntimeError(error.decode(errors="replace"))
        return {t["id"]: t["state"] for t in json.loads(data)["tunnels"]}

    async with server, await asyncssh.listen(HOST, 0, server_factory=SSH, server_host_keys=[key]) as ssh:
        config = f'''version=1
[servers.test]
host="{HOST}"
port={ssh.get_port()}
username="test"
auth="publickey"
private_key_file={json.dumps(str(path))}
host_key_sha256="{key.get_fingerprint()}"
'''
        sockets = []
        try:
            for mode in MODES:
                sock = socket.socket()
                sockets.append(sock)
                sock.bind((HOST, 0))
                ports[mode] = sock.getsockname()[1]
                config += f'''[tunnels.{mode}]
server="test"
type="{mode}"
auto_start=true
listen={{port={ports[mode]}}}
'''
                if mode.endswith("_tcp"):
                    config += f'destination={{host="{HOST}",port={target}}}\n'
            (tmp / "config.toml").write_text(config)
        finally:
            for sock in sockets:
                sock.close()
        daemon = await asyncio.create_subprocess_exec(
            binaries / ("tunnelxd" + suffix), "--socket", endpoint, "--config", tmp / "config.toml")
        try:
            descriptors = Path(f"/proc/{daemon.pid}/fd")
            baseline = None
            for cycle in range(cycles):
                if cycle:
                    await cli("tunnel", "start-all")
                for _ in range(80):
                    assert daemon.returncode is None, daemon.returncode
                    await asyncio.sleep(.15)
                    try:
                        states = await cli("status")
                    except RuntimeError:
                        if cycle:
                            raise
                        continue
                    if states == dict.fromkeys(MODES, "Running"):
                        break
                    assert "Failed" not in states.values(), states
                else:
                    raise AssertionError("Timed out waiting for all four tunnels")
                if gui and cycle == 0:
                    # A GUI crash must leave all four live listeners with the same daemon.
                    process = await asyncio.create_subprocess_exec(
                        gui, env=dict(os.environ, TUNNELX_SOCKET=endpoint))
                    try:
                        await asyncio.sleep(5)
                        if process.returncode is not None:
                            raise RuntimeError(f"GUI exited during startup ({process.returncode})")
                    finally:
                        if process.returncode is None:
                            process.kill()
                            await asyncio.wait_for(process.wait(), 10)
                    if await cli("status") != states:
                        raise RuntimeError("GUI exit changed daemon state")
                await asyncio.wait_for(asyncio.gather(*(
                    probe(port, mode.endswith("socks5"), target) for mode, port in ports.items()
                )), 20)
                if gui and cycle == 0:
                    print("PASS GUI process startup and forwarding after forced GUI exit")
                assert await cli("tunnel", "stop-all") == dict.fromkeys(MODES, "Stopped")
                await asyncio.sleep(.2)
                if descriptors.is_dir():
                    count = len(list(descriptors.iterdir()))
                    if baseline is None:
                        baseline = count
                    # Allow ephemeral runtime descriptors, not one leak per session.
                    assert count <= baseline + 3, (cycle, baseline, count)
        finally:
            if daemon.returncode is None:
                daemon.terminate()
                await asyncio.wait_for(daemon.wait(), 10)
    print(f"PASS packaged executables, four concurrent SSH forwarding modes, {cycles} cycles")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", type=Path)
    parser.add_argument("--gui", type=Path, help="Start and terminate the installed GUI during live traffic tests")
    parser.add_argument("--cycles", type=int, default=3)
    args = parser.parse_args()
    if not 2 <= args.cycles <= 1000:
        parser.error("Use between 2 and 1000 cycles")
    with tempfile.TemporaryDirectory(dir=None if os.name == "nt" else "/tmp") as tmpdir:
        asyncio.run(test(args.binaries.resolve(), Path(tmpdir), args.cycles, args.gui.resolve() if args.gui else None))
