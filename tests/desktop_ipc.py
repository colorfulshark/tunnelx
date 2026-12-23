"""Black-box test for the same local RPC used by the webview and tray."""
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

BIN = Path(os.getenv("CARGO_TARGET_DIR", "target")) / "debug"


def rpc(method, **params):
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(3)
        client.connect(str(control))
        request = dict(jsonrpc="2.0", id=3, method=method, params=dict(api_version=1, **params))
        client.sendall(json.dumps(request).encode() + b"\n")
        return json.loads(client.makefile("rb").readline())


def run(editable):
    args = ["--desktop", "--credentials-dir", config.parent] if editable else []
    daemon = subprocess.Popen([BIN/"tunnelxd", *args, "--socket", control, "--config", config])
    try:
        for _ in range(100):
            if control.exists():
                break
            assert daemon.poll() is None
            time.sleep(.05)
        data = rpc("desktop.snapshot")["result"]["desktop"]
        doc = data["document"]
        assert data["editable"] == editable
        if not editable:
            assert "db" in doc["tunnels"]
            assert "desktop" not in rpc("status.snapshot")["result"]
            denied = rpc("config.replace", document=doc, revision=data["revision"])
            assert denied["error"]["message"] == "CONFIG_READ_ONLY"
            return
        assert not doc["servers"] and not doc["tunnels"]
        doc["servers"]["a"] = dict(name="测试主机", host="127.0.0.1", port=listener.getsockname()[1], username="user",
                                    auth="password", password_secret_ref="login")
        doc["tunnels"]["db"] = dict(server="a", type="local_socks5", listen=dict(port=41230))
        params = dict(document=doc, revision=data["revision"])
        doc["tunnels"]["db"]["listen"]["host"] = "0.0.0.0"
        assert "error" in rpc("config.replace", **params)
        doc["tunnels"]["db"]["listen"]["host"] = "127.0.0.1"
        doc["servers"]["a"]["password"] = "must-not-leak"
        rejected = rpc("config.replace", **params)
        assert "error" in rejected and "must-not-leak" not in str(rejected)
        del doc["servers"]["a"]["password"]
        first = rpc("config.replace", **params)["result"]
        assert first["tunnels"][0]["state"] == "Stopped"
        assert "error" in rpc("config.replace", **params)
        assert "测试主机" in config.read_text() and config.stat().st_mode & 0o777 == 0o600
        assert "must-not-leak" not in config.read_text()
        subprocess.check_call([BIN/"tunnelx", "--socket", control, "tunnel", "start", "db"])
        for _ in range(50):
            view = rpc("desktop.snapshot")["result"]
            if view["tunnels"][0]["state"] == "Failed":
                break
            time.sleep(.05)
        assert view["desktop"]["events"][-1]["error"] == "SECRET_NOT_FOUND"
        params["revision"] = view["desktop"]["revision"]
        credential = config.parent/"login"
        credential.write_text("test-credential")
        credential.chmod(0o600)
        rpc("tunnel.start", id="db")
        # Hold the SSH handshake open so edits deterministically race an active tunnel.
        with listener.accept()[0] as pending:
            doc["servers"]["a"]["username"] = "changed"
            assert rpc("config.replace", **params)["error"]["message"] == "TUNNEL_ACTIVE"
            doc["servers"]["a"]["username"] = "user"
            doc["tunnels"]["other"] = dict(server="a", type="remote_socks5",
                                             listen=dict(port=41231), auto_start=True)
            updated = rpc("config.replace", **params)["result"]
            assert [s["state"] for s in updated["tunnels"]] == ["Connecting", "Stopped"]
            assert "test-credential" not in str(updated)
            params["revision"] = updated["desktop"]["revision"]
            rpc("tunnel.stop", id="db")
            pending.settimeout(3)
            while pending.recv(512):
                pass
        config.write_text(config.read_text() + "\n# manual change\n")
        assert "error" in rpc("config.replace", **params)
        assert "# manual change" in config.read_text()
    finally:
        daemon.terminate()
        daemon.wait(timeout=5)


with tempfile.TemporaryDirectory() as tmp:
    control = Path(tmp)/"control.sock"
    config = Path(tmp)/"config.toml"
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(5)
        run(True)
        run(False)
