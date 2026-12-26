"""Run as Administrator in a disposable Windows VM with Python 3 and Wintun.

Usage: python tests/windows_tun.py target/release/ws2tcp-local.exe
Temporarily redirects both address families. No external Router is needed.
"""
import base64
import ctypes
import hashlib
import ipaddress
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

TARGETS = ("203.0.113.7", "2001:db8::7")
DNS = "192.0.2.200"
PORT = 40001


class Router(socketserver.StreamRequestHandler):
    """Echo one short, masked binary frame on the expected tunnel paths."""

    def handle(self):
        self.request.settimeout(5)
        request = self.rfile.readline(4096).split()
        if len(request) < 2 or request[1] not in self.server.expected:
            return
        key = None
        for line in self.rfile:
            if line == b"\r\n":
                break
            if line.lower().startswith(b"sec-websocket-key:"):
                key = line.split(b":", 1)[1].strip()
        if key is None:
            return
        accept = hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest()
        self.wfile.write(
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
            b"Connection: Upgrade\r\nSec-WebSocket-Accept: "
            + base64.b64encode(accept) + b"\r\n\r\n"
        )
        header = self.rfile.read(2)
        assert header[0] == 0x82 and 128 <= header[1] < 254
        mask = self.rfile.read(4)
        payload = self.rfile.read(header[1] & 127)
        data = bytes(x ^ mask[i % 4] for i, x in enumerate(payload))
        self.wfile.write(bytes((130, len(data))) + data)
        self.server.expected.remove(request[1])
        self.rfile.read(1)  # wait for the client to close


def check_packets():
    for ip in TARGETS:
        family = socket.AF_INET6 if ":" in ip else socket.AF_INET
        for kind in (socket.SOCK_STREAM, socket.SOCK_DGRAM):
            with socket.socket(family, kind) as client:
                client.connect((ip, PORT))
                client.sendall(b"test")
                assert client.recv(32) == b"test"

    query = bytes.fromhex("abcd01000001000000000000076578616d706c6503636f6d0000010001")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
        client.sendto(query, ("198.18.0.2", 53))
        answer = client.recv(1024)
        assert answer[:2] == query[:2]
        ip = ipaddress.IPv4Address(answer[-4:])
        assert ip in ipaddress.ip_network("198.18.0.0/15")
    with socket.create_connection((str(ip), PORT)) as client:
        client.sendall(b"fake")
        assert client.recv(32) == b"fake"


def routes():
    output = subprocess.check_output(["route.exe", "print"])
    return sorted(line.strip() for line in output.splitlines()
                  if DNS.encode() in line or b"ws2tcp-local" in line
                  or b"198.18.0.1" in line or b"8000::/1" in line)


def run(binary):
    kernel = ctypes.windll.kernel32
    if not kernel.GetConsoleCP():
        assert kernel.AllocConsole()
    before = routes()
    socket.setdefaulttimeout(5)
    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Router) as router:
        router.expected = {
            f"/{proto}:{host}:{PORT}".encode()
            for host in (TARGETS[0], f"[{TARGETS[1]}]")
            for proto in ("tcp", "udp")
        } | {f"/tcp:example.com:{PORT}".encode()}
        threading.Thread(target=router.serve_forever, daemon=True).start()
        args = [binary, "--tun", "--no-http", "--proxy-mode", "global",
                "--gateway", f"ws://127.0.0.1:{router.server_address[1]}",
                "--dns-hijack", "--dns-upstream", DNS + ":53", "--fake-ip"]
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "tun.log"
            with log.open("wb") as output:
                proc = subprocess.Popen(args, stdout=output, stderr=output,
                                        creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
                try:
                    for _ in range(200):
                        if proc.poll() is not None:
                            raise RuntimeError(log.read_text(errors="replace"))
                        if b"dual-stack TUN ready" in log.read_bytes():
                            break
                        time.sleep(.1)
                    else:
                        raise TimeoutError("Wintun startup timed out")
                    assert routes() != before
                    check_packets()
                    assert not router.expected, router.expected
                finally:
                    if proc.poll() is None:
                        kernel.GenerateConsoleCtrlEvent(1, proc.pid)  # CTRL_BREAK_EVENT
                        try:
                            proc.wait(timeout=10)
                        except subprocess.TimeoutExpired:
                            proc.kill()
                            proc.wait()
                            raise
                    router.shutdown()
                assert proc.returncode == 0, log.read_text(errors="replace")
    assert routes() == before, "Wintun or bypass routes left behind"
    print("Dual-stack TCP/UDP, Fake-IP and route cleanup passed")


if __name__ == "__main__":
    run(sys.argv[1])
