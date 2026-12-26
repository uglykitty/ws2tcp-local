"""Run inside a disposable Podman --network none container with NET_ADMIN."""
import os
import socket
import subprocess
import time
from contextlib import contextmanager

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


def test_tun():
    dst = "192.0.2.9"
    endpoint = (dst, 18080)
    args = ["--tun", "--no-http", "--tun-route", dst,
            "--gateway", "ws://127.0.0.1:18000"]
    before = routes()
    # Only the client (uid 1234) uses the TUN route. The router and the echo
    # endpoints (uid 0) reach the same target address through loopback.
    ip("addr", "add", dst + "/32", "dev", "lo")
    ip("route", "del", "local", dst, "dev", "lo", "table", "local")
    ip("route", "add", "local", dst, "dev", "lo", "src", dst, "table", "100")
    ip("rule", "add", "priority", "50", "from", "198.18.0.1", "lookup", "main")
    ip("rule", "add", "priority", "100", "uidrange", "0-0", "lookup", "100")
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
        conflict = subprocess.run([binary, *args[:-1], "ws://" + dst + ":18000"],
                                  capture_output=True, timeout=3)
        assert conflict.returncode != 0 and b"would capture" in conflict.stderr
        result = subprocess.run([binary, *args, "--tun-route", dst], timeout=3)
        assert result.returncode != 0
        assert routes() == before and socket.if_nameindex() == [(1, "lo")]
    finally:
        ip("rule", "del", "priority", "50")
        ip("rule", "del", "priority", "100")
        ip("route", "del", "local", dst, "dev", "lo", "table", "100")
        ip("addr", "del", dst + "/32", "dev", "lo")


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


test_tun()
test_dns()
print("TUN and DNS passed")
