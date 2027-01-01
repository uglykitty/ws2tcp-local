"""Run in a disposable rootless Podman container as namespace root.
Use --dns 127.0.0.1 --network none --device /dev/net/tun --cap-add NET_ADMIN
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


def routes(version="-4"):
    return subprocess.check_output(["ip", version, "route"], text=True)


def read(sock, size):
    data = b""
    while len(data) < size:
        chunk = sock.recv(size - len(data))
        assert chunk
        data += chunk
    return data


def ip(*args):
    subprocess.run(["ip", *args], check=True)


def rules(version="-4"):
    return subprocess.check_output(["ip", version, "rule"], text=True)


def dual_ready():
    return all("9000:" in rules(v) for v in ("-4", "-6"))


def test_tun(v6=False):
    version = "-6" if v6 else "-4"
    family = socket.AF_INET6 if v6 else socket.AF_INET
    src = "fd53:7773:3274::1" if v6 else "198.18.0.1"
    dst = "2001:db8::9" if v6 else "192.0.2.9"
    prefix = dst + ("/128" if v6 else "/32")
    def route(*args):
        ip(version, *args)

    endpoint = (dst, 18080)
    args = ["--tun", "--no-http", "--gateway", "ws://127.0.0.1:18000"]
    before = routes(version)
    original_rules = rules(version)
    # Only the client (uid 1234) uses the TUN route. The router and the echo
    # endpoints (uid 0) reach the same target address through loopback.
    route("addr", "add", prefix, "dev", "lo", *(["nodad", "noprefixroute"] if v6 else []))
    route("route", "del", "local", dst, "dev", "lo", "table", "local")
    route("route", "add", "local", dst, "dev", "lo", "src", dst, "table", "100")
    route("rule", "add", "priority", "12000", "uidrange", "0-0", "lookup", "100")
    try:
        with service("--bind", local, "--port", "18000", program="ws2tcp-router") as router:
            def ready():
                with socket.socket() as probe:
                    return probe.connect_ex((local, 18000)) == 0
            wait_for(ready, router)
            with socket.create_server(("", 18080), family=family) as tcp, socket.socket(family, socket.SOCK_DGRAM) as udp:
                tcp.settimeout(4)
                udp.bind(("", 18080))
                with service(*args) as process:
                    wait_for(dual_ready, process)
                    def lookup(uid):
                        return subprocess.run(["ip", version, "route", "get", "2001:db8::7" if v6 else "203.0.113.7",
                                               "uid", str(uid)], capture_output=True, text=True)
                    assert "dev tun" in lookup(1234).stdout
                    assert lookup(0).returncode != 0
                    assert routes(version) == before
                    for port in [1080, 3128]:
                        with socket.socket() as probe:
                            assert probe.connect_ex((local, port)) != 0
                    os.seteuid(1234)
                    try:
                        with socket.create_connection(endpoint) as client:
                            assert client.getsockname()[0] == src
                            client.sendall(b"hello")
                            remote, _ = tcp.accept()
                            with remote:
                                assert read(remote, 5) == b"hello"
                                remote.sendall(b"world")
                                assert read(client, 5) == b"world"
                        with socket.socket(family, socket.SOCK_DGRAM) as client:
                            for payload in [b"first", b"second"]:
                                client.sendto(payload, endpoint)
                                packet, peer = udp.recvfrom(512)
                                assert packet == payload
                                udp.sendto(packet.upper(), peer)
                                answer, peer = client.recvfrom(512)
                                assert (answer, peer[:2]) == (payload.upper(), endpoint)
                    finally:
                        os.seteuid(0)
        assert routes(version) == before
        assert "9000:" not in rules(version) and "8999:" not in rules(version)
        assert socket.if_nameindex() == [(1, "lo")]
    finally:
        route("rule", "del", "priority", "12000")
        route("route", "del", "local", dst, "dev", "lo", "table", "100")
        route("addr", "del", prefix, "dev", "lo")
        assert rules(version) == original_rules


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
    def snapshot():
        return rules(), rules("-6")

    before = snapshot()
    args = [binary, "--tun", "--no-http", "--gateway", "ws://127.0.0.1:18000"]
    with subprocess.Popen(args) as process:
        try:
            wait_for(dual_ready, process)
        finally:
            process.kill()
            process.wait(timeout=3)
    assert socket.if_nameindex() == [(1, "lo")]
    with service(*args[1:]) as process:
        wait_for(lambda: all("default dev tun" in subprocess.check_output(
            ["ip", v, "route", "show", "table", "all"], text=True) for v in ("-4", "-6")), process)
        assert all(s.count("9000:") == 1 for s in snapshot())
    assert snapshot() == before
    for version in ("-4", "-6"):
        ip(version, "rule", "add", "priority", "9000", "lookup", "main")
        try:
            occupied = snapshot()
            result = subprocess.run(args, timeout=3, capture_output=True)
            assert result.returncode != 0 and snapshot() == occupied
            assert socket.if_nameindex() == [(1, "lo")]
        finally:
            ip(version, "rule", "del", "priority", "9000", "lookup", "main")


@contextmanager
def rule_list(body=b"||tun-echo.test\n"):
    class Handler(BaseHTTPRequestHandler):
        def do_HEAD(self):
            self.send_response(200)
            self.send_header("Last-Modified", "Mon, 10 Nov 2025 12:00:00 GMT" if b"tun-echo" in body else "Tue, 11 Nov 2025 12:00:00 GMT")
            self.end_headers()

        def do_GET(self):
            self.do_HEAD()
            self.wfile.write(base64.b64encode(body))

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
    server = ("198.18.0.2", 53)
    args = ["--tun", "--no-http", "--gateway", "ws://127.0.0.1:18000"]
    before = (routes(), rules())
    with (rule_list() as url, socket.socket(type=socket.SOCK_DGRAM) as upstream,
          socket.create_server((local, 18081)) as echo, socket.socket(type=socket.SOCK_DGRAM) as udp):
        args.extend(["--proxy-mode", "auto", "--gfwlist-url", url])
        echo.settimeout(3)
        udp.bind((local, 18081))
        upstream.bind((local, 53))
        with service("--bind", local, "--port", "18000", program="ws2tcp-router"), service(*args) as process:
            wait_for(dual_ready, process)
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
                    answer6 = client.recvfrom(512)[0]
                    assert answer6[6:8] == b"\0\1"
                    target6 = (socket.inet_ntop(socket.AF_INET6, answer6[-16:]), 18081)
                    assert target6[0].startswith("fd53:7773:3274:")
                    with socket.create_connection(("fd53:7773:3274::2", 53)) as stream:
                        query6 = question("tun-echo.test", 28)
                        stream.sendall(len(query6).to_bytes(2, "big") + query6)
                        assert read(stream, int.from_bytes(read(stream, 2), "big")) == answer6
                    with socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) as client6:
                        client6.sendto(question("tun-echo.test", 28), ("fd53:7773:3274::2", 53))
                        response, peer = client6.recvfrom(512)
                        assert response == answer6 and peer[:2] == ("fd53:7773:3274::2", 53)
                        client6.sendto(b"v6", target6)
                        packet, peer = udp.recvfrom(512)
                        assert packet == b"v6"
                        udp.sendto(b"ok", peer)
                        response, peer = client6.recvfrom(512)
                        assert response == b"ok" and peer[:2] == target6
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
        with service("--bind", local, "--port", "18000", program="ws2tcp-router"), service(*args) as process:
            wait_for(dual_ready, process)
            os.seteuid(1234)
            try:
                with socket.socket(type=socket.SOCK_DGRAM) as client:
                    client.sendto(question("direct.test"), server)
                    target = (socket.inet_ntoa(client.recvfrom(512)[0][-4:]), 18081)
                    assert target[0].startswith(("198.18.", "198.19."))
                    client.sendto(b"direct", target)
                    packet, peer = upstream.recvfrom(512)
                    assert packet[2:] == question("direct.test")[2:]
                    upstream.sendto(packet[:2] + bytes.fromhex("81800001000100000000") +
                                    packet[12:] + bytes.fromhex("c00c000100010000003c00047f000001"), peer)
                    packet, peer = udp.recvfrom(512)
                    assert packet == b"direct"
                    udp.sendto(b"yes", peer)
                    assert client.recvfrom(512) == (b"yes", target)
                with (socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) as client6,
                      socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) as echo6):
                    echo6.bind(("::1", 18081))
                    query6 = question("direct.test", 28)
                    client6.sendto(query6, ("fd53:7773:3274::2", 53))
                    addr = socket.inet_ntop(socket.AF_INET6, client6.recvfrom(512)[0][-16:])
                    assert addr.startswith("fd53:7773:3274:")
                    client6.sendto(b"direct6", (addr, 18081))
                    packet, peer = upstream.recvfrom(512)
                    assert packet[2:] == query6[2:]
                    upstream.sendto(packet[:2] + bytes.fromhex("81800001000100000000") +
                                    packet[12:] + bytes.fromhex("c00c001c00010000003c0010") +
                                    socket.inet_pton(socket.AF_INET6, "::1"), peer)
                    packet, peer = echo6.recvfrom(512)
                    assert packet == b"direct6"
                    echo6.sendto(b"yes6", peer)
                    packet, peer = client6.recvfrom(512)
                    assert packet == b"yes6" and peer[:2] == (addr, 18081)
            finally:
                os.seteuid(0)
    assert (routes(), rules()) == before


def test_tun_learning():
    # Only the router can resolve tun-echo.test through its hosts file.
    # The TUN client receives a lease even though the list omits the name.
    import tempfile
    from pathlib import Path
    with (tempfile.TemporaryDirectory() as work, rule_list(b"||other.test\n") as url,
          socket.socket(type=socket.SOCK_DGRAM) as upstream,
          socket.create_server((local, 18082)) as echo):
        upstream.bind((local, 53))
        echo.settimeout(3)
        path = Path(work) / "local.toml"
        path.write_text('[learning]\nenabled=true\nmin_failures=1\n')
        control = str(Path(work) / "ctl")
        args = ["--tun", "--no-http", "--proxy-mode", "auto", "--gateway", "ws://127.0.0.1:18000",
                "--control", control, "--config", str(path), "--gfwlist-url", url]
        with service("--bind", local, "--port", "18000", program="ws2tcp-router"), service(*args) as process:
            wait_for(dual_ready, process)
            os.seteuid(1234)
            try:
                with socket.socket(type=socket.SOCK_DGRAM) as client:
                    client.sendto(question("tun-echo.test"), ("198.18.0.2", 53))
                    addr = socket.inet_ntoa(client.recvfrom(512)[0][-4:])
                    assert addr.startswith(("198.18.", "198.19."))
                with socket.create_connection((addr, 18082)) as stream:
                    stream.sendall(b"hello")
                    packet, peer = upstream.recvfrom(512)
                    assert packet[2:] == question("tun-echo.test")[2:]
                    upstream.sendto(packet[:2] + bytes.fromhex("8183") + packet[4:], peer)
                    remote, _ = echo.accept()
                    with remote:
                        assert read(remote, 5) == b"hello"
                        remote.sendall(b"world")
                        assert read(stream, 5) == b"world"
            finally:
                os.seteuid(0)
            assert subprocess.check_output([binary, "learn", "export", "--control", control]) == b"tun-echo.test\n"


test_tun()
test_tun(v6=True)
test_global_recovery()
test_hijack()
test_tun_learning()
test_dns()
print("TUN and DNS passed")
