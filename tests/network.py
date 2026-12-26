"""Run in a disposable rootless Podman container as namespace root.
Use --network none --device /dev/net/tun --cap-add NET_ADMIN
--add-host tun-echo.test:127.0.0.1 with iproute2 and ws2tcp-router on PATH.
"""
import base64
import os
import socket
import subprocess
import time
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread

if not os.path.exists("/run/.containerenv") or socket.if_nameindex() != [(1, "lo")]:
    raise SystemExit("requires an isolated Podman container with only loopback")

socket.setdefaulttimeout(3)
binary = "target/debug/ws2tcp-local"
local = "127.0.0.1"


@contextmanager
def service(*args, program=binary):
    with subprocess.Popen([program, *args]) as process:
        try:
            yield process
            assert process.poll() is None
        finally:
            process.terminate()
            process.wait(timeout=3)


def wait_for(check, process):
    for _ in range(150):
        if check():
            return
        assert process.poll() is None
        time.sleep(.02)
    raise TimeoutError("service did not start")


def routes():
    return subprocess.check_output(["ip", "route"], text=True)


def read(sock, size):
    data = b""
    while len(data) < size:
        chunk = sock.recv(size - len(data))
        assert chunk
        data += chunk
    return data


def ip(*args):
    subprocess.run(["ip", *args], check=True)


def rules():
    return subprocess.check_output(["ip", "-4", "rule"], text=True)


def test_tun(global_mode=False):
    dst = "192.0.2.9"
    endpoint = (dst, 18080)
    args = ["--tun", "--no-http", "--tun-route", dst,
            "--gateway", "ws://127.0.0.1:18000"]
    if global_mode:
        args[2:4] = ["--tun-global"]
    before = routes()
    original_rules = rules()
    # Only the client (uid 1234) uses the TUN route. The router and the echo
    # endpoints (uid 0) reach the same target address through loopback.
    ip("addr", "add", dst + "/32", "dev", "lo")
    ip("route", "del", "local", dst, "dev", "lo", "table", "local")
    ip("route", "add", "local", dst, "dev", "lo", "src", dst, "table", "100")
    if not global_mode:
        ip("rule", "add", "priority", "50", "from", "198.18.0.1", "lookup", "main")
    ip("rule", "add", "priority", "12000", "uidrange", "0-0", "lookup", "100")
    try:
        with service("--bind", local, "--port", "18000", program="ws2tcp-router") as router:
            def ready():
                with socket.socket() as probe:
                    return probe.connect_ex((local, 18000)) == 0
            wait_for(ready, router)
            with socket.create_server(("", 18080)) as tcp, socket.socket(type=socket.SOCK_DGRAM) as udp:
                tcp.settimeout(4)
                udp.bind(("", 18080))
                with service(*args) as process:
                    if global_mode:
                        wait_for(lambda: "9000:" in rules(), process)
                        def lookup(uid):
                            return subprocess.run(["ip", "-4", "route", "get", "203.0.113.7",
                                                   "uid", str(uid)], capture_output=True, text=True)
                        assert "dev tun" in lookup(1234).stdout
                        assert lookup(0).returncode != 0
                        assert routes() == before
                    else:
                        wait_for(lambda: dst in routes(), process)
                    for port in [1080, 3128]:
                        with socket.socket() as probe:
                            assert probe.connect_ex((local, port)) != 0
                    os.seteuid(1234)
                    try:
                        with socket.create_connection(endpoint) as client:
                            assert client.getsockname()[0] == "198.18.0.1"
                            client.sendall(b"hello")
                            remote, _ = tcp.accept()
                            with remote:
                                assert read(remote, 5) == b"hello"
                                remote.sendall(b"world")
                                assert read(client, 5) == b"world"
                        with socket.socket(type=socket.SOCK_DGRAM) as client:
                            for payload in [b"first", b"second"]:
                                client.sendto(payload, endpoint)
                                packet, peer = udp.recvfrom(512)
                                assert packet == payload
                                udp.sendto(packet.upper(), peer)
                                assert client.recvfrom(512) == (payload.upper(), endpoint)
                    finally:
                        os.seteuid(0)
        assert routes() == before
        if global_mode:
            assert "9000:" not in rules() and "8999:" not in rules()
            return
        conflict = subprocess.run([binary, *args[:-1], "ws://" + dst + ":18000"],
                                  capture_output=True, timeout=3)
        assert conflict.returncode != 0 and b"would capture" in conflict.stderr
        result = subprocess.run([binary, *args, "--tun-route", dst], timeout=3)
        assert result.returncode != 0
        assert routes() == before and socket.if_nameindex() == [(1, "lo")]
    finally:
        if not global_mode:
            ip("rule", "del", "priority", "50")
        ip("rule", "del", "priority", "12000")
        ip("route", "del", "local", dst, "dev", "lo", "table", "100")
        ip("addr", "del", dst + "/32", "dev", "lo")
        assert rules() == original_rules


def test_dns():
    endpoint = (local, 1053)
    query = bytes.fromhex("abcd01000001000000000000") + b"\x04test\0\0\x01\0\x01"
    reply = bytes.fromhex("abcd8183") + query[4:]

    def frame(data):
        return len(data).to_bytes(2, "big") + data

    with socket.create_server((local, 5300)) as tcp, socket.socket(type=socket.SOCK_DGRAM) as udp:
        tcp.settimeout(3)
        udp.bind((local, 5300))
        with service("dns", "--upstream", f"{local}:5300") as process:
            with socket.socket() as client:
                wait_for(lambda: client.connect_ex(endpoint) == 0, process)
                for _ in range(2):
                    client.sendall(frame(query))
                    remote, _ = tcp.accept()
                    with remote:
                        assert read(remote, len(query) + 2) == frame(query)
                        remote.sendall(frame(reply))
                    assert read(client, len(reply) + 2) == frame(reply)
            with socket.socket(type=socket.SOCK_DGRAM) as client:
                client.sendto(query, endpoint)
                packet, peer = udp.recvfrom(512)
                assert packet == query
                udp.sendto(b"XX" + reply[2:], peer)
                udp.sendto(reply, peer)
                assert client.recvfrom(512) == (reply, endpoint)


def question(host, kind=1):
    labels = b"".join(bytes([len(s)]) + s.encode() for s in host.split("."))
    return bytes.fromhex("abcd01000001000000000000") + labels + b"\0" + kind.to_bytes(2, "big") + b"\0\1"


def test_global_recovery():
    before = rules()
    args = [binary, "--tun", "--tun-global", "--no-http", "--gateway", "ws://127.0.0.1:18000"]
    with subprocess.Popen(args) as process:
        try:
            wait_for(lambda: "9000:" in rules(), process)
        finally:
            process.kill()
            process.wait(timeout=3)
    assert "tun" not in routes()
    with service(*args[1:]) as process:
        wait_for(lambda: "tun" in subprocess.check_output(
            ["ip", "route", "show", "table", "all"], text=True), process)
        assert rules().count("9000:") == 1
    assert rules() == before
    ip("rule", "add", "priority", "9000", "lookup", "main")
    try:
        occupied = rules()
        result = subprocess.run(args, timeout=3, capture_output=True)
        assert result.returncode != 0 and rules() == occupied
    finally:
        ip("rule", "del", "priority", "9000", "lookup", "main")


@contextmanager
def rule_list():
    class Handler(BaseHTTPRequestHandler):
        def do_HEAD(self):
            self.send_response(200)
            self.send_header("Last-Modified", "Mon, 10 Nov 2025 12:00:00 GMT")
            self.end_headers()

        def do_GET(self):
            self.do_HEAD()
            self.wfile.write(base64.b64encode(b"||tun-echo.test\n"))

    with HTTPServer((local, 0), Handler) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield f"http://{local}:{server.server_port}/list"
        finally:
            server.shutdown()
            worker.join()


def test_hijack():
    # Podman --add-host tun-echo.test:127.0.0.1 makes this resolvable only
    # by the real Router. The mock DNS upstream below never returns it.
    assert socket.gethostbyname("tun-echo.test") == local
    server = ("203.0.113.53", 53)
    args = ["--tun", "--no-http", "--tun-global", "--gateway", "ws://127.0.0.1:18000",
            "--dns-hijack", "--dns-upstream", "127.0.0.1:5300", "--fake-ip"]
    before = (routes(), rules())
    with (rule_list() as url, socket.socket(type=socket.SOCK_DGRAM) as upstream,
          socket.create_server((local, 18081)) as echo, socket.socket(type=socket.SOCK_DGRAM) as udp):
        args.extend(["--proxy-mode", "auto", "--gfwlist-url", url])
        echo.settimeout(3)
        udp.bind((local, 18081))
        upstream.bind((local, 5300))
        with service("--bind", local, "--port", "18000", program="ws2tcp-router"), service(*args) as process:
            wait_for(lambda: "9000:" in rules(), process)
            os.seteuid(1234)
            try:
                with socket.socket(type=socket.SOCK_DGRAM) as client:
                    query = question("tun-echo.test")
                    client.sendto(query, server)
                    answer, src = client.recvfrom(512)
                    assert src == server and answer[:2] == query[:2] and answer[6:8] == b"\0\1"
                    assert answer[-4:-2] in (b"\xc6\x12", b"\xc6\x13")
                    target = (socket.inet_ntoa(answer[-4:]), 18081)
                    with socket.create_connection(server) as stream:
                        stream.sendall(len(query).to_bytes(2, "big") + query)
                        assert read(stream, int.from_bytes(read(stream, 2), "big")) == answer
                    client.sendto(question("tun-echo.test", 28), server)
                    assert client.recvfrom(512)[0][6:8] == b"\0\0"
                    with socket.create_connection(target) as stream:
                        stream.sendall(b"hello")
                        remote, _ = echo.accept()
                        with remote:
                            assert read(remote, 5) == b"hello"
                            remote.sendall(b"world")
                            assert read(stream, 5) == b"world"
                    client.sendto(b"ping", target)
                    packet, peer = udp.recvfrom(512)
                    assert packet == b"ping"
                    udp.sendto(b"pong", peer)
                    assert client.recvfrom(512) == (b"pong", target)
                    txt = question("tun-echo.test", 16)
                    client.sendto(txt, server)
                    packet, peer = upstream.recvfrom(512)
                    assert packet == txt
                    reply = packet[:2] + b"\x81\x80" + packet[4:]
                    upstream.sendto(reply, peer)
                    assert client.recvfrom(512) == (reply, server)
            finally:
                os.seteuid(0)
        # A domain outside the list must resolve through the configured real DNS,
        # without a Router or another round of synthesis.
        with service(*args) as process:
            wait_for(lambda: "9000:" in rules(), process)
            os.seteuid(1234)
            try:
                with socket.socket(type=socket.SOCK_DGRAM) as client:
                    client.sendto(question("direct.test"), server)
                    target = (socket.inet_ntoa(client.recvfrom(512)[0][-4:]), 18081)
                    client.sendto(b"direct", target)
                    packet, peer = upstream.recvfrom(512)
                    assert packet[2:] == question("direct.test")[2:]
                    upstream.sendto(packet[:2] + bytes.fromhex("81800001000100000000") +
                                    packet[12:] + bytes.fromhex("c00c000100010000003c00047f000001"), peer)
                    packet, peer = udp.recvfrom(512)
                    assert packet == b"direct"
                    udp.sendto(b"yes", peer)
                    assert client.recvfrom(512) == (b"yes", target)
            finally:
                os.seteuid(0)
    assert (routes(), rules()) == before


test_tun()
test_tun(global_mode=True)
test_global_recovery()
test_hijack()
test_dns()
print("TUN and DNS passed")
