#!/bin/bash
set -euo pipefail
cfg=$(mktemp -d)
name=ws2tcp-test-$$
cleanup() {
    podman rm -f "$name" >/dev/null || true
    rm -rf "$cfg"
}
trap cleanup EXIT
printf '[Interface]\nPrivateKey = %s\n' "$(wg genkey)" > "$cfg/wg0.conf"
printf 'gateway = "ws://127.0.0.1:9999"\nproxy_mode = "auto"\n' > "$cfg/local.toml"
chmod 600 "$cfg/wg0.conf"
chmod 644 "$cfg/local.toml"
chmod 711 "$cfg"
podman run -d --name "$name" --network pasta:-I,eth0 --cap-add NET_ADMIN \
    --device /dev/net/tun --sysctl net.ipv4.ip_forward=1 \
    --sysctl net.ipv6.conf.all.disable_ipv6=0 -v "$cfg:/etc/ws2tcp:ro" localhost/ws2tcp-gateway
trap 'podman logs "$name"' ERR
for i in {1..50}; do
    podman exec "$name" ip route get 198.18.0.2 | grep -q "dev tun" && break
    sleep 0.4
done
sleep 0.4
podman exec "$name" ip route get 198.18.0.2 | grep 'dev tun'
podman exec "$name" nft list table ip gateway_nat
pid=$(podman inspect -f '{{.State.Pid}}' "$name")
for transport in +notcp +tcp; do
    query=(podman unshare nsenter -t "$pid" -n dig @198.18.0.2 www.google.com "$transport" +tries=1 +time=3 +nocookie)
    "${query[@]}" A +short | grep -E '^198\.(18|19)\.'
    reply=$("${query[@]}" AAAA)
    grep 'status: NOERROR' <<<"$reply"
    grep 'ANSWER: 0,' <<<"$reply"
done
