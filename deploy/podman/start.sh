set -euo pipefail
umask 077
cd /etc/ws2tcp
nft -f /gateway.nft
ip link add wg0 type wireguard
# Accept the VM's single Address directive. Reject unsupported wg-quick options.
sed -E '/^[[:space:]]*Address[[:space:]]*=/d' wg0.conf > /run/wg.conf
wg setconf wg0 /run/wg.conf
: > /run/wg.conf
ip addr add 192.168.200.6/24 dev wg0
ip link set wg0 mtu 1420 up
wg show wg0 endpoints | awk '{print $2}' | while read -r endpoint; do
    ip rule add pref 8850 to "${endpoint%:*}" lookup main
done
ip rule add pref 8860 to 192.168.200.0/24 lookup main
subnet=$(ip -4 route show dev eth0 scope link | awk 'NR==1 {print $1}')
ip rule add pref 8870 to "$subnet" lookup main
ip -6 rule add pref 8880 to fe80::/64 lookup main

children=()
cleanup() {
    for pid in "${children[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait || true
}
trap cleanup EXIT
trap 'exit 0' TERM INT
setpriv --reuid=994 --regid=994 --clear-groups --inh-caps=+net_admin \
    --ambient-caps=+net_admin ws2tcp-local --config /etc/ws2tcp/local.toml \
    --tun --no-http --proxy-mode auto &
children+=("$!")
for ((i=0;i<100;i++)); do
    kill -0 "${children[0]}"
    if [[ $(ip route get 198.18.0.2) == *'dev tun'* ]]; then break; fi
    sleep 0.2
done
((i<100)) || { echo 'TUN route unavailable' >&2; exit 1; }
dnsmasq --keep-in-foreground --pid-file= --conf-file=/dev/null --group=nogroup \
    --listen-address=192.168.200.6 --bind-dynamic --no-resolv --no-hosts \
    --server=198.18.0.2 --cache-size=0 --filter-AAAA --edns-packet-max=1232 \
    --log-facility=- &
children+=("$!")
wait -n
exit 1
