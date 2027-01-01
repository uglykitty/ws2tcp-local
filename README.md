# ws2tcp-local

[systemd service examples](examples/systemd/README.md)

[中文](README.zh_CN.md)

`ws2tcp-local` is a local HTTP proxy client for `ws2tcp-router`.

It accepts local browser proxy connections and routes each requested TCP target
in auto proxy mode with a built-in gfwlist domain set. Matched domains go
through the remote WebSocket router, and unmatched domains connect directly. In
global proxy mode, every request goes through the remote WebSocket router and
`ws2tcp-local` does not download gfwlist. It supports both HTTP `CONNECT`
tunnels and ordinary `http://` proxy requests, and can optionally bind a second
listener speaking SOCKS5 (`socks5h`: hostnames are forwarded to the gateway or
direct connection as-is, not resolved locally).

```text
matched:   browser -> ws2tcp-local -> ws://gateway/tcp:<host>:<port> -> ws2tcp-router -> <host>:<port>
unmatched: browser -> ws2tcp-local -> <host>:<port>
```

For example, when a browser sends a tunnel request:

```text
CONNECT www.google.com:443 HTTP/1.1
```

`ws2tcp-local` connects to:

```text
ws://1.2.3.4:8000/tcp:www.google.com:443
```

and then forwards bytes in both directions.

For ordinary HTTP proxy requests such as:

```text
GET http://example.com/path HTTP/1.1
```

`ws2tcp-local` connects to `tcp:example.com:80`, rewrites the request to
origin-form, and forwards the response back to the client.

In `auto` proxy mode, `ws2tcp-local` checks and parses the original gfwlist from
these URLs at startup, then refreshes it on a configurable interval that
defaults to 60 seconds. The primary URL is tried first, falling back to GitLab
when it is unreachable:

```text
https://wangguofang.net/raw.githubusercontent.com/gfwlist/gfwlist/master/gfwlist.txt
https://gitlab.com/gfwlist/gfwlist/raw/master/gfwlist.txt
```

To use other sources, set `gfwlist_urls` in the config file or repeat
`--gfwlist-url`. The URLs are tried in order, and they replace the built-in
ones: the built-in URLs are not tried after them. The downloaded `gfwlist.txt` is cached in
the platform cache directory:

- Linux and other Unix-like systems: `$XDG_CACHE_HOME/ws2tcp-local/gfwlist.txt`,
  or `~/.cache/ws2tcp-local/gfwlist.txt` when `XDG_CACHE_HOME` is not set.
- macOS: `~/Library/Caches/ws2tcp-local/gfwlist.txt`.
- Windows: `%LOCALAPPDATA%\ws2tcp-local\gfwlist.txt`.

After a successful download, `ws2tcp-local` stores the remote `Last-Modified`
time on the cached file. Later startup and refresh checks compare that cached
timestamp with the remote `Last-Modified` timestamp and download again only when
they differ. If loading fails before rules are available, `auto` mode routes
directly by default; only hosts matching the loaded rule set use the WebSocket
gateway. You can also merge a custom domain rules file from the TOML
configuration; in `auto` mode, that file is checked on the same refresh interval
and reloaded only when its modification time changes. Set proxy mode to `global`
to skip rule loading and proxy every request.

## Build

`ws2tcp-local-core` is included as a git submodule. Clone with submodules, or
initialize them in an existing checkout:

```bash
git clone --recursive https://github.com/uglykitty/ws2tcp-local.git
# or, in an existing checkout:
git submodule update --init

cargo build --release
```

## Run

```bash
cargo run -- --listen 127.0.0.1:3128 --gateway wss://wangguofang.net/tunnel
```

Then configure Chrome or Firefox to use `127.0.0.1:3128` as an HTTP proxy.

To also expose a SOCKS5 (`socks5h`) proxy, pass `--socks-listen`. Without a
value it binds `127.0.0.1:1080`; give it a value to override the address.
Omit the flag entirely to keep the SOCKS5 listener disabled:

```bash
cargo run -- --listen 127.0.0.1:3128 --socks-listen --gateway wss://wangguofang.net/tunnel
```

The SOCKS5 listener shares the same gateway, routing rules, and proxy mode as
the HTTP listener; only the no-authentication SOCKS5 method is supported. It
accepts both `CONNECT` and `UDP ASSOCIATE`: a UDP client gets a local relay
socket back and can send datagrams to any number of destinations within that
association, each proxied through the gateway (a `ws2tcp-router` 0.2.0 or
later) or connected directly, by the same routing rules as `CONNECT`. A
destination idle for 60 seconds, or the whole association once its SOCKS5
control connection closes, is torn down.

If the remote router requires HTTP Basic authentication:

```bash
cargo run -- --listen 127.0.0.1:3128 --gateway wss://wangguofang.net/tunnel --basic-auth user:pass
```

Or use an environment variable:

```bash
WS2TCP_LOCAL_BASIC_AUTH=user:pass cargo run -- --gateway wss://wangguofang.net/tunnel
```

`ws2tcp-local` authenticates to the gateway with exactly one method at a time, chosen
with `--auth-mode` (or `auth_mode` in the config file). The default is `token`. Basic Auth
on every connection is kept only for compatibility with routers that have no token
authentication, and will be phased out.

- `token` (the default): needs a `ws2tcp-router` with token authentication, which it has by
  default when it has credentials configured. No health check is sent: the client logs in
  once with the credentials from `--basic-auth` (`POST /auth/token`), and that login is the
  check. It then opens tunnels with a short-lived access token that it renews by itself in
  the background, so the password is not sent on every connection. There is no fallback to
  Basic Auth: if the login fails (wrong credentials, gateway unreachable, or no token
  endpoints), startup fails with the reason. What is given up compared with `basic` is the
  check that the gateway is a `ws2tcp-router` and that a WebSocket upgrade works through it,
  which now shows at the first tunnel.
- `basic` (compatibility only): on startup it checks the gateway with a health check and
  Basic Auth. If the credentials are wrong it prints what to fix and exits with status 1
  instead of starting the proxy; it also exits if the gateway cannot be reached or is a
  `ws2tcp-router` without the `/` health check. Every proxied connection then sends the
  Basic Auth credentials, and a warning at startup reminds that this mode is on its way out.

Without credentials (no `--basic-auth` and no `WS2TCP_LOCAL_BASIC_AUTH`) authentication is
not enabled: nothing is sent at startup in either mode, and the proxy starts right away and
uses the gateway without authentication.

```bash
cargo run -- --gateway wss://wangguofang.net/tunnel --basic-auth user:pass
```

A router that has no token authentication (an older `ws2tcp-router`) needs the compatibility
mode:

```bash
cargo run -- --gateway wss://wangguofang.net/tunnel --basic-auth user:pass --auth-mode basic
```

Behind a reverse proxy, `token` mode needs the same path prefix to also forward plain
HTTP `POST <gateway>/auth/token` and `POST <gateway>/auth/refresh` to the router.

`wss://` gateways are supported:

```bash
cargo run -- --listen 127.0.0.1:3128 --gateway wss://wangguofang.net/tunnel
```

When connecting directly to `ws2tcp-router`, the gateway URL should not include a
path prefix: `ws2tcp-local` appends `/tcp:<host>:<port>`, and `ws2tcp-router`
expects the final WebSocket request path to start with `/tcp:`.

Use a gateway path such as `wss://wangguofang.net/tunnel` only when a reverse proxy
in front of `ws2tcp-router` strips that prefix before forwarding the WebSocket
upgrade request. In that deployment, `ws2tcp-local` connects to
`/tunnel/tcp:<host>:<port>`, and the reverse proxy must forward it to
`ws2tcp-router` as `/tcp:<host>:<port>`.

Configuration files are also supported:

```toml
listen = "127.0.0.1:3128"
# socks_listen = "127.0.0.1:1080"
gateway = "wss://wangguofang.net/tunnel"
# basic_auth = "user:passwd"
buffer_size = 16384
log_level = "ws2tcp_local=info"
proxy_mode = "auto"
insecure = false
# http3 = "on"
custom_domain_rules = "custom-domains.txt"
rule_refresh_interval_secs = 60
# Connection deadline in seconds, including proxy or gateway handshake. CLI override --connect-timeout-secs. Does not limit relay time.
connect_timeout_secs = 10
# gfwlist_urls = ["https://mirror.example/gfwlist.txt"]
```

```bash
cargo run -- --config ws2tcp-local.toml
```

Command-line arguments override values loaded from the config file:

```bash
cargo run -- --config ws2tcp-local.toml --listen 127.0.0.1:9000
```

An example config file is available at
[`examples/ws2tcp-local.toml`](examples/ws2tcp-local.toml).
The same template can be printed to stdout without starting the proxy:

```bash
ws2tcp-local --generate-config > ws2tcp-local.toml
```

## Podman

Build the image from the repository root, with the submodule initialized:

```bash
podman build -t ws2tcp-local .
```

Create a configuration file for the container. The listener must bind to all
interfaces so it can be reached through the published port:

```toml
listen = "[::]:3128"
gateway = "wss://wangguofang.net/tunnel"
# basic_auth = "user:passwd"
proxy_mode = "auto"
```

The published image is available from GitHub Container Registry. Run it with
Podman and mount the configuration file at the image's default configuration
path. The `:ro` option keeps the configuration read-only inside the container:

```bash
podman run --name ws2tcp-local -t \
  -p 3128:3128 \
  -v "${PWD}/ws2tcp-local.toml:/etc/ws2tcp-local/ws2tcp-local.toml:ro" \
  ghcr.io/uglykitty/ws2tcp-local:latest
```

Use `127.0.0.1:3128` as the HTTP proxy on the host. To mount the configuration
at another path, override the image's default command. Remove the existing
named container first with `podman rm ws2tcp-local`, or choose another name:

```bash
podman run --name ws2tcp-local -t \
  -p 3128:3128 \
  -v "${PWD}/ws2tcp-local.toml:/config/local.toml:ro" \
  ghcr.io/uglykitty/ws2tcp-local:latest --config /config/local.toml
```

The custom domain rules file uses one Squid `dstdomain` entry per line. Blank
lines and `#` comments are ignored:

```text
# One Squid dstdomain entry per line.
.paypal.com
.paypalobjects.com
.googleadservices.com
```

Relative `custom_domain_rules` paths are resolved from the config file's
directory. In `auto` mode, changes to this file are picked up on the next rule
refresh when the file modification time changes.

You can also provide the same file directly on the command line:

```bash
cargo run -- --gateway wss://wangguofang.net/tunnel --custom-domain-rules custom-domains.txt
```

Proxy mode can also be set from the command line. `auto` is the default; it
loads rules and directly connects unmatched domains. Use `global` to route
every request through the gateway while skipping gfwlist download:

```bash
cargo run -- --gateway wss://wangguofang.net/tunnel --proxy-mode global
```

On Unix, start the proxy with `--control <PATH>` and change settings of the running
process with `ws2tcp-local config --control <PATH>`:

The subcommands (`netstat`, `config`, `reset-quic`) use `$XDG_RUNTIME_DIR/ws2tcp-local.sock`
when `--control` is omitted, so with that path you can leave it out. macOS has no
`$XDG_RUNTIME_DIR`; there the default is `~/Library/Application Support/ws2tcp-local/ws2tcp-local.sock`
(the directory must exist, as it does once the config file is there):

```bash
ws2tcp-local config get --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"            # all settings
ws2tcp-local config get mode --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
ws2tcp-local config set mode direct --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
ws2tcp-local config set mode global --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"   # or auto
ws2tcp-local config set http3 on --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"      # off, on or only
```

Use `--proxy-mode direct` or TOML `proxy_mode = "direct"` to bypass the gateway while keeping listeners open.
Startup skips gateway authentication and rule downloads. Changes affect new connections only.
Proxied TCP requests still honor the configured upstream proxy. TUN removes full capture routes
and retains Fake-IP routes for cached addresses. Traffic outside TUN uses system routing.

`mode` is `auto`, `global` or `direct`. Switching to `auto` downloads the rules first and keeps the
current mode until they are loaded; if that fails, unmatched domains are connected directly.
`http3` is `off`, `on` (HTTP/3 first, TCP as the fallback) or `only` (no fallback); it applies to new tunnels, and it is refused when the gateway
is not `wss://` or an upstream proxy is set. Changes are logged and not written back to the
config file. `ws2tcp-local reset-quic --control <PATH>` drops the cached HTTP/3 connection,
so the next tunnel dials a new one. `SIGUSR1` and `SIGUSR2` are no longer handled. The
control socket is not available on Windows.

For `wss://` gateways, TLS server certificates are verified by default. To
connect to a gateway with an untrusted certificate, such as a self-signed
certificate used during development, enable insecure mode explicitly:

```bash
cargo run -- --gateway wss://wangguofang.net/tunnel --insecure
```

Or in the TOML configuration:

```toml
insecure = true
```

## In-process TUN on Linux and Windows, and standalone DNS forwarding

On Windows and Linux, `--tun` captures IPv4 and IPv6. Choose the outgoing path
with `--proxy-mode`. On Linux use a dedicated service account. Capture affects other users
in the same network namespace, including LAN traffic.

| Options | Input | Forwarding |
| --- | --- | --- |
| `--proxy-mode auto` | HTTP, optional SOCKS5 | Rules |
| `--proxy-mode global` | HTTP, optional SOCKS5 | Router |
| `--tun --proxy-mode auto` | Dual-stack TUN, optional proxy ports | Rules |
| `--tun --proxy-mode global` | Dual-stack TUN, optional proxy ports | Router |

Without a CLI or config setting, the policy defaults to `global` with TUN and
`auto` otherwise. Use `--no-http` to disable HTTP or `--socks-listen` to enable
SOCKS5. TUN options are CLI-only. Replace the gateway below.

```sh
# Forward captured traffic through the Router
ws2tcp-local --gateway wss://example.com/tunnel --tun --no-http --proxy-mode global

# Restore names with Fake-IP and select Router or direct by domain
ws2tcp-local --gateway wss://example.com/tunnel --tun --no-http \
  --proxy-mode auto
```

### Windows setup

1. Extract the Windows `-tun.zip` release with the DLL beside the executable.
   For the standalone EXE, download [Wintun](https://www.wintun.net/) (tested with 0.14.1). Copy
   `wintun/bin/amd64/wintun.dll` (or `arm64` for ARM64) beside the executable
   in a trusted directory. Ordinary HTTP/SOCKS use does not load the DLL.
2. Run PowerShell as Administrator. For example, with an existing gateway config:

   ```powershell
   .\ws2tcp-local.exe --config .\ws2tcp-local.toml --tun --no-http --proxy-mode global
   ```

3. Use Ctrl+C or Ctrl+Break to stop. The CLI removes the Wintun adapter and
   routes. Test in an isolated VM with
   `python tests/windows_tun.py target/release/ws2tcp-local.exe`.

In `auto` mode Windows routes only the Fake-IP pools through Wintun.
`global` adds two /1 routes per family with exceptions for the gateway and upstream DNS.
Wintun uses DNS peer `198.18.0.2`. Physical adapter DNS settings stay unchanged.
Restart after changing networks and keep a route to your management host.

### Linux setup and shared behavior

- Linux requires read/write access to `/dev/net/tun`, `CAP_NET_ADMIN` and IPv6 support.
  The CLI configures routes directly via rtnetlink. For a dedicated service account,
  restrict execution to that account and run `sudo setcap cap_net_admin=ep /usr/local/bin/ws2tcp-local` after each installation.
  Setup rolls back if either family fails. The defaults for `--tun-address`
  and `--tun-address6` are `198.18.0.1/32` and `fd53:7773:3274::1/128`.
- TUN assigns Fake-IP addresses to domain A and AAAA queries before routing, even when learning is off.
  Localhost, the gateway and upstream proxy keep their original DNS paths to prevent loops.
  Each new TCP or UDP flow uses the current rules. Direct flows query the DNS server saved before TUN startup.
  The Router resolves proxied names. A synthetic address does not guarantee that a name exists.
- `--fake-ip-family` or TOML `fake_ip_family` defaults to `dual`. For all synthetic answers, `ipv4`
  returns empty NOERROR for AAAA and `ipv6` does the same for A. The aliases `--dns-family` and `dns_family` still work.
- Linux `auto` routes only the two Fake-IP pools through TUN. Point client DNS at
  `198.18.0.2` to apply domain rules. LAN and WireGuard routes stay in effect.
- Linux uses policy table 20265 and priorities 8999 and 9000 for each family. Local
  destinations, higher-priority rules and ordinary outbound sockets owned by
  the service UID keep their original paths. **Other applications under the
  same UID bypass capture too.** Normal shutdown removes the rules. After a
  forced kill the routes disappear and a restart with the same UID and
  interface address can reuse the tagged rules.
- TUN automatically enables Fake-IP and intercepts UDP and TCP port 53 packets entering TUN.
  The first valid system DNS server is selected at startup. DNS interception
  fails explicitly if none is available. Linux system DNS settings stay intact.
  Loopback queries, DoH and DoT are not rewritten.
- Fake-IP A and AAAA queries use `198.18.0.0/15`
  and `fd53:7773:3274::/111` respectively with a 60-second TTL. Mappings last ten minutes and stay
  pinned during active flows. Known addresses support PTR. For synthesized names, HTTPS and
  SVCB receive empty answers. Other record types go upstream. Mappings live in memory. Clear client DNS caches after restart.
  Unknown virtual addresses are rejected.
- Only TCP and UDP are forwarded. Other protocols
  entering the TUN may be dropped.

### Standalone DNS forwarding

To forward explicit UDP and TCP DNS queries to an upstream IP and port, run separately:

```sh
ws2tcp-local dns --upstream 127.0.0.1:5300
dig @127.0.0.1 -p 1053 example.org
```

The loopback listener defaults to `--listen 127.0.0.1:1053`. No system DNS changes,
port 53 interception or Fake-IP. Upstream requests time out after five seconds.
Failures drop the UDP query or close the TCP connection.

## Learning from direct connection failures

Learning is off by default. Keep `proxy_mode` at the top level and add the learning table at the
end of the file. Paths are relative to the config directory. Use a separate writable file per instance.

```toml
proxy_mode = "auto"

[learning]
enabled = true
fallback = true
direct_timeout_secs = 3
min_failures = 3
gateway_success_rate = 0.8
window_hours = 24
expire_days = 7
file = "learned-domains.json"
```

HTTP, SOCKS5 and TUN share TCP learning. TUN defaults to global mode, so select `auto` explicitly
and use TUN DNS. On Unix, start the service in one terminal and query it from another.
Append `--control PATH` to each command if you use a different socket.

```bash
ws2tcp-local --config ws2tcp-local.toml --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
```

```bash
ws2tcp-local learn list
ws2tcp-local learn stats
ws2tcp-local learn export > candidates.txt
```

- `list` groups direct failures by domain and port. Defaults require at least three direct failures
  and three fallback attempts in 24 hours, below 20% direct success and at least 80% gateway success
  with at least one reply. Export deduplicates domains across ports. Review candidates manually
  before merging them into custom rules. No rules change automatically.
- In auto mode, a DNS failure, timeout, reset or unreachable network during direct connection setup
  triggers one gateway attempt. The shorter of the two configured connection deadlines applies to
  direct setup. Refused connections are counted without retry. Payload is never replayed.
  UDP, IP literals, common local names, private addresses and upstream proxy connections are excluded.
- Success requires nonempty gateway data. It does not indicate HTTP status. An attempt ending without
  data counts as a failure. Unresolved names may reach the gateway. Set `fallback = false` for
  direct observations only.
- JSON records include domains, ports, times and results for both successes and failures.
  Up to 50,000 observations are retained. Expired entries are pruned on load and insertion.
  Use `ws2tcp-local learn clear` to erase observations.

## Upstream proxy

When the machine can only reach the network through another proxy server, for
example on a corporate network, point `ws2tcp-local` at it with
`--upstream-proxy`:

```bash
cargo run -- --gateway wss://wangguofang.net/tunnel \
  --upstream-proxy socks5h://127.0.0.1:1080
```

Or in the TOML configuration:

```toml
upstream_proxy = "http://user:pass@proxy.example:3128"
```

Supported schemes are `http://` (an HTTP proxy, used with `CONNECT`),
`socks5h://` (a SOCKS5 proxy that resolves hostnames itself) and `socks5://`
(hostnames are resolved locally first). `user:pass@` credentials
are optional; percent-encode special characters in them. The port defaults to
80 for `http://` and 1080 for the SOCKS5 schemes.

All outgoing connections go through it: the tunnels, the startup health check
and the token login to the gateway, the requests that a routing rule sends
direct (which the proxy then connects to for you), and the downloads of the
rule lists. The proxy environment variables (`HTTP_PROXY`, `ALL_PROXY`, ...)
are not used while it is set. Logs show the proxy's address
but never its credentials, which the command line and the config file do keep
in plain text, so restrict access to them. An empty `--upstream-proxy ""`
turns off a proxy set in the config file.

## HTTP/3

`--http3 <MODE>` (or `http3 = "<MODE>"` in the config file) sets how the gateway tunnels use
HTTP/3 (RFC 9220) instead of HTTP/1.1, all of them on one shared QUIC connection:

- `off` (the default) uses TCP only.
- `on` (also plain `--http3`, and `http3 = true`) tries HTTP/3 first. If it fails (UDP blocked, no
  RFC 9220 support), connections fall back to HTTP/1.1 over TCP for the next 60 seconds.
- `only` has no fallback: when HTTP/3 does not work, tunnels fail instead of using TCP. Because
  there is nothing to fall back to, the proxy refuses to start with a `ws://` gateway or with
  `--upstream-proxy`.

The gateway (and any reverse proxy in front of `ws2tcp-router`) must support WebSocket over HTTP/3
on UDP. It applies only to `wss://` gateways, and `on` is ignored with `--upstream-proxy`, since
QUIC cannot pass through an HTTP or SOCKS5 proxy. The token endpoints still use HTTP over TCP.
`--http3-only` and `http3_only = true` were replaced by `--http3 only` and `http3 = "only"`; an
old config file with `http3_only = true` is refused.

### Inspecting the QUIC connection

All tunnels share one QUIC connection, so a system tool such as `ss` sees only a UDP socket. To
see the connection itself, start the proxy with `--control <PATH>` (a Unix socket, mode 0600;
Linux and other Unix systems only) and query it from another terminal:

```bash
ws2tcp-local --config ws2tcp-local.toml --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
ws2tcp-local netstat --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
ws2tcp-local netstat --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock" --watch 2   # refresh, adds Tx/s and Rx/s
ws2tcp-local netstat --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock" --json
```

It lists each QUIC connection with its addresses, state, RTT, open tunnels, lost packets and UDP
bytes sent and received, and says when HTTP/3 is paused after a failure (tunnels use TCP for
60 seconds). The table fits the terminal; a narrow one gets a few lines per connection.

## Options

```text
--generate-config       Print a TOML configuration template to stdout and exit
--config <PATH>        TOML config file path. CLI arguments override config values
--listen <ADDR>        Local proxy listen address. Default: 127.0.0.1:3128
--socks-listen [<ADDR>]
                       Also bind a local SOCKS5 (socks5h) proxy. Pass without a
                       value to use 127.0.0.1:1080. Omitted, no SOCKS5 listener
                       is started
--gateway <URL>        Base ws:// or wss:// ws2tcp-router URL. Required unless
                       provided by --config
--basic-auth <USER:PASS>
                       HTTP Basic auth credential for the remote WebSocket gateway.
                       Falls back to WS2TCP_LOCAL_BASIC_AUTH when omitted
--auth-mode <MODE>     How to authenticate to the gateway, one method at a time:
                       token (no health check, log in once for an access token)
                       or basic (health check, then Basic Auth on every
                       connection; compatibility only, being phased out).
                       Default: token
--buffer-size <BYTES>  TCP read buffer size. Default: 16384
--log-level <FILTER>   Logging filter, overriding RUST_LOG. Example: ws2tcp_local=debug
--custom-domain-rules <PATH>
                       Custom domain rules file, one Squid dstdomain entry per line
--rule-refresh-interval-secs <SECONDS>
                       Rule list refresh interval in seconds. Default: 60
--proxy-mode <MODE>    Proxy mode: auto, global or direct. Default: auto
--insecure             Skip verification of the remote WebSocket gateway TLS
                       certificate. Default: disabled
--http3 [<MODE>]       How gateway tunnels use HTTP/3 (WebSocket over QUIC,
                       RFC 9220): off, on (fall back to HTTP/1.1 over TCP) or
                       only (no fallback). Without a value: on. Needs a wss://
                       gateway; only also needs no --upstream-proxy.
                       Default: off
--control <PATH>       Listen on this Unix socket for netstat, config and
                       reset-quic commands with the same --control <PATH>.
                       Default: none
--upstream-proxy <URL> Send all outgoing connections through a proxy server:
                       http://, socks5h:// or socks5:// URL, optionally with
                       user:pass@. Default: none
```

Subcommand:

```text
netstat --control <PATH> [--json] [--watch <SECONDS>]
                       Show the HTTP/3 connections of a running proxy that was
                       started with --control
config get [mode|http3] --control <PATH>
                       Show a setting of a running proxy, or all of them
config set <mode|http3> <VALUE> --control <PATH>
                       Change a setting of a running proxy: mode auto|global|direct,
                       http3 off|on|only
reset-quic --control <PATH>
                       Drop the cached HTTP/3 connection of a running proxy
```

## License

MIT. See [`LICENSE`](LICENSE).
