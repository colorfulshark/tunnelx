"""Runs on either side of Docker's network boundary."""
import socket
import socketserver
import sys
import threading


class Echo(socketserver.StreamRequestHandler):
    def handle(self):
        # A response only after EOF catches accidental full close on half-close.
        self.connection.settimeout(15)
        payload = self.rfile.read(5 * 1024 * 1024)
        self.wfile.write(self.server.label + payload)


def serve(label, port=0, ipv6=False):
    class Server(socketserver.ThreadingTCPServer):
        address_family = socket.AF_INET6 if ipv6 else socket.AF_INET
        daemon_threads = True
        allow_reuse_address = True

    server = Server(("::1" if ipv6 else "127.0.0.1", port), Echo)
    server.label = label
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def probe(port, address="tcp", size=128, label=b"server"):
    with socket.create_connection(("127.0.0.1", port), timeout=15) as conn:
        with conn.makefile("rb") as reader:
            if address != "tcp":
                conn.sendall(bytes([5, 1, 0]))
                assert reader.read(2) == bytes([5, 0])
                host = {
                    "v4": bytes([1, 127, 0, 0, 1]),
                    "v6": bytes([4]) + socket.inet_pton(socket.AF_INET6, "::1"),
                    "dns": bytes([3, 9]) + b"localhost",
                }[address]
                conn.sendall(bytes([5, 1, 0]) + host + (19000).to_bytes(2, "big"))
                assert reader.read(10) == bytes([5, 0, 0, 1]) + bytes(6)
            payload = bytes(range(256)) * size
            conn.sendall(payload)
            conn.shutdown(socket.SHUT_WR)
            assert reader.read() == label + payload, (port, address)


if __name__ == "__main__":
    if sys.argv[1] == "serve":
        serve(b"server", 19000)
        serve(b"server", 19000, ipv6=True)
        threading.Event().wait()
    elif sys.argv[1] == "tcp":
        probe(19001, label=b"client")
    else:
        for kind in ("v4", "v6", "dns"):
            probe(19002, kind)
