#!/bin/bash
# Build from trusted Debian 13 host binaries, without pulling a base image.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release --locked --bin ws2tcp-local
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export PATH=/usr/sbin:/usr/bin
mkdir -p "$root"/{etc,run,tmp,usr/bin}
chmod 1777 "$root/tmp"
cp target/release/ws2tcp-local "$root/usr/bin/"
for bin in bash ip wg nft dnsmasq setpriv sed awk sleep; do
    cp -L "$(command -v "$bin")" "$root/usr/bin/$bin"
done
for file in "$root"/usr/bin/*; do
    ldd "$file" | awk '$2=="=>" && $3 ~ /^\// {print $3} $1 ~ /^\// {print $1}'
done | sort -u | while read -r lib; do
    cp -L --parents "$lib" "$root"
done
cp --parents /etc/{protocols,services,ssl/certs/ca-certificates.crt} "$root"
echo 'nobody:x:65534:65534:nobody:/:/bin/false' > "$root/etc/passwd"
echo 'nogroup:x:65534:' > "$root/etc/group"
cp deploy/podman/{start.sh,gateway.nft} "$root/"
sudo podman build --no-cache -t localhost/ws2tcp-gateway -f deploy/podman/Containerfile "$root"
