# systemd examples

Choose one service. Run the commands from this directory. Start with a configured
`~/.config/ws2tcp-local/ws2tcp-local.toml` containing your gateway and credentials.
Use mode 0600 for the user file. Keep listeners on loopback and remove
`socks_listen` for TUN-only operation. Copy any custom rules alongside the
system configuration and update paths as needed.

## User proxy

Install the binary at `~/.cargo/bin/ws2tcp-local`. This service starts on login.

```sh
install -Dm644 ws2tcp-local.service ~/.config/systemd/user/ws2tcp-local.service
systemctl --user daemon-reload
systemctl --user enable --now ws2tcp-local
```

## System TUN

Install the binary at `/usr/local/bin/ws2tcp-local`. The unit grants CAP_NET_ADMIN
to the service. No file capabilities are needed. Ensure the service account
can read and write /dev/net/tun. Its own connections bypass capture.

```sh
sudo useradd --system --home-dir /var/lib/ws2tcp-local --shell /usr/sbin/nologin ws2tcp-local
sudo install -d -m750 -g ws2tcp-local /etc/ws2tcp-local
sudo install -m640 -g ws2tcp-local ~/.config/ws2tcp-local/ws2tcp-local.toml /etc/ws2tcp-local/
```

Choose **global** for all TCP/UDP traffic or **auto** for domain rules and
Fake-IP. For auto, create `/etc/ws2tcp-local/tun.env` with a line such as
`DNS_UPSTREAM=192.0.2.53:53`. Replace the example address with a reachable
direct DNS server. DNS queries must enter TUN for Fake-IP to work.

Before starting over SSH, preserve a route to the management peer. For
example, add these lines under [Service] in a drop-in, replacing the example
IP with the SSH peer and checking priority 8998 is free. This uses iproute2.

```ini
[Service]
ExecStartPre=/usr/sbin/ip rule add priority 8998 to 192.0.2.10/32 lookup main
ExecStopPost=-/usr/sbin/ip rule del priority 8998 to 192.0.2.10/32 lookup main
```

### Optional systemd-resolved integration for auto

Use this when /etc/resolv.conf points to /run/systemd/resolve/stub-resolv.conf
and /run/systemd/resolve/resolv.conf lists direct uplink servers. The example
requires iproute2, the default TUN addresses and tun0 available. The privileged
post-start hook routes DNS queries through tun0 until the link disappears.
Regenerate the service-local NSS file when the host NSS configuration changes.

```sh
sed 's/^hosts:.*/hosts: files dns/' /etc/nsswitch.conf | sudo tee /etc/ws2tcp-local/nsswitch.conf >/dev/null
sudo install -Dm644 resolved.conf /etc/systemd/system/ws2tcp-tun-auto.service.d/resolved.conf
```

### Start the selected system service

```sh
unit=ws2tcp-tun-auto.service # or ws2tcp-tun-global.service
sudo install -m644 "$unit" /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now "$unit"
sudo systemctl status "$unit"
```

Stop and disable the current unit before switching modes. Both units use
routing table 20265 and the same control socket.
