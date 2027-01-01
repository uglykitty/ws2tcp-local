# Changelog

## 0.18.0 - 2027-01-01

### Changed

- TUN now issues Fake-IP addresses for both direct and proxied domains. Routing moves to TCP and UDP flow creation, so cached leases follow mode changes. Direct flows resolve through the pre-TUN DNS server. Localhost and transport endpoints are exempt.
- Clear client DNS caches after upgrading. The Fake-IP family setting now applies to all synthesized domains.

### Added

- Opt in with `[learning]` and `enabled = true` in auto mode. HTTP, SOCKS5 and TUN TCP connections can fall back once to the gateway if direct setup fails, before any payload is sent.
- Only a nonempty gateway reply counts as success. Observations are stored locally. Unresolved names may be disclosed to the gateway when fallback is enabled.
- Use `learn list`, `learn stats`, `learn export` and `learn clear` over the Unix control socket. Review exports before updating routing rules.

## 0.17.0 - 2027-01-01

### Added

- Start with `--proxy-mode direct` or switch at runtime with `ws2tcp-local config set mode direct`. Override the connection deadline with `--connect-timeout-secs`.
- Use `proxy_mode = "direct"` to keep local listeners available without contacting the gateway at startup. New connections bypass the gateway and retain any configured TCP upstream proxy.
- Set `connect_timeout_secs` to limit connection setup, including proxy and gateway handshakes. The default is 10 seconds. Established connections have no new idle limit.
- HTTP and SOCKS5 TCP logs include request IDs, destinations and setup times. Debug logs report byte counts on normal closure.

### Changed

- TUN drops full capture routes in direct mode and handles cached Fake-IP destinations directly.
- Use AWS-LC for rustls and Tokio's I/O-safe registration contract for Linux TUN devices.

## 0.16.0 - 2026-12-31

### Added

- **`--fake-ip-family` (and `fake_ip_family` in the config file; the legacy names
  `--dns-family` and `dns_family` are aliases) selects which address families are
  synthesized for proxied names:** `dual` (the default), `ipv4` or `ipv6`. For proxied
  domains, `ipv4` returns an empty NOERROR answer to AAAA queries and `ipv6` does the
  same for A queries. Direct DNS queries always go upstream unchanged.
- **Podman deployment for the WireGuard gateway in `deploy/podman/`:** a rootless Podman
  container with its own network namespace (pasta, `eth0`, exclusively owning `wg0`,
  `tun0` and policy table 20265), run as a user systemd (Quadlet) service. It builds and
  smoke-tests with `./build.sh` and `./smoke.sh`; see `deploy/podman/README.md`.

### Fixed

- **A closed TUN TCP or UDP receive stream now fails the TUN service** instead of
  silently stalling the TUN loop, and UDP reception stays alive after malformed packets
  (requires `ws2tcp-local-core` 0.13.0, with `ws2tcp-netstack` 0.3.0).

### Changed

- Built on `ws2tcp-local-core` 0.13.0.

## 0.15.0 - 2026-12-27

### Changed

- TUN auto mode now returns Fake-IP answers only for proxy domains. Linux and Windows keep real IP traffic on system routes, including LAN and WireGuard traffic.
- Linux users should point client DNS at `198.18.0.2` for domain routing. Switching to global mode adds default routes without losing active Fake-IP mappings.
- Intercepted DNS queries log the domain, record type, response source and latency.

## 0.14.0 - 2026-12-27

### Changed

- `--tun` automatically enables DNS interception and Fake-IP in both auto and global mode.
  Existing scripts can still pass `--dns-hijack` and `--fake-ip`.
  TUN startup now requires a usable system DNS server.

## 0.13.1 - 2026-12-26

### Added

- TUN reads system DNS at startup. Fake-IP enables DNS interception automatically.
- Dual-stack TUN on Linux and Windows with global or rule-based forwarding,
  optional DNS interception and Fake-IP. Windows TUN requires Administrator
  privileges. Use the matching Windows TUN ZIP for the bundled Wintun DLL.
- Standalone DNS forwarding and Linux systemd examples for proxy and TUN modes.
- Native Linux interface and route configuration using rtnetlink.

## 0.12.1 - 2026-12-26

### Fixed

- SOCKS5 UDP ASSOCIATE now binds and advertises the interface used by the TCP
  connection so LAN clients can reach the relay. Only the TCP peer's IP and
  the source port of its first valid UDP datagram are accepted.

## 0.12.0 - 2026-10-29

### Changed

- `--gateway` defaults to `wss://wangguofang.net/tunnel`, so it is no longer required when
  neither the command line nor the config file sets it. Builds on `ws2tcp-local-core` 0.11.0.
- Log output uses ANSI colors only when stdout is a terminal and `NO_COLOR` is not set, so
  redirected logs and the systemd journal no longer contain escape codes.

## 0.11.0 - 2026-10-18

### Changed

- On macOS, where `$XDG_RUNTIME_DIR` does not exist, `netstat`, `config` and `reset-quic` use
  `~/Library/Application Support/ws2tcp-local/ws2tcp-local.sock` when `--control` is omitted.
  Linux and other systems behave as before.

## 0.10.0 - 2026-10-12

### Added

- **`--gfwlist-url` and `gfwlist_urls` set where the gfwlist is downloaded from.** Repeat the flag,
  or list the URLs in the config file, to try several in order. They replace the built-in URLs,
  which are not tried after them. Requires `ws2tcp-local-core` 0.10.0.

### Changed

- The primary built-in gfwlist URL is
  `https://wangguofang.net/raw.githubusercontent.com/gfwlist/gfwlist/master/gfwlist.txt`, without
  `refs/heads`.

## 0.9.0 - 2026-10-10

### Changed

- Built on `ws2tcp-local-core` 0.9.0, where the HTTP/3 mode is a single setting. The command
  line and the config file behave as in 0.8.0.

## 0.8.0 - 2026-10-10

### Changed

- **`--http3` takes `off`, `on` or `only`, and `--http3-only` is removed.** `--http3` without a
  value is `on`, as it was. `--http3 only` is the former `--http3-only`: tunnels fail instead of
  falling back to TCP, and the proxy refuses to start with a `ws://` gateway or with
  `--upstream-proxy`. `--http3 off` now overrides an `http3` from the config file.
- **`http3` in the config file takes `"off"`, `"on"` or `"only"`** (`true` and `false` still work,
  as `"on"` and `"off"`). `http3_only = true` is no longer accepted: the proxy refuses to start
  and says to use `http3 = "only"`.

Requires `ws2tcp-local-core` 0.8.0.

## 0.7.0 - 2026-10-10

### Added

- **`ws2tcp-local config get [mode|http3]` and `config set <mode|http3> <VALUE>`** read and
  change the settings of a running proxy through the control socket. `mode` is `auto` or
  `global`; `http3` is `off`, `on` (`--http3`) or `only` (`--http3-only`) and applies to new
  tunnels. `set http3 on|only` is refused when the gateway is not `wss://` or an upstream proxy
  is set. Changes are not written to the config file.
- **`ws2tcp-local reset-quic`** drops the cached HTTP/3 connection through the control socket.
- `netstat`, `config` and `reset-quic` use `$XDG_RUNTIME_DIR/ws2tcp-local.sock` when
  `--control` is omitted.

### Removed

- **`SIGUSR1` and `SIGUSR2` are no longer handled.** Use `config set mode global|auto` instead
  of `SIGUSR1` (which toggled the mode) and `reset-quic` instead of `SIGUSR2`. They need the
  proxy to be started with `--control`. A service that sent `kill -USR2` must run
  `ws2tcp-local reset-quic` instead.

Requires `ws2tcp-local-core` 0.7.0.

## 0.6.0 - 2026-10-10

### Added

- **`--http3-only`** (`http3_only = true` in the config file) is `--http3` without the
  fallback: when HTTP/3 does not work, tunnels fail instead of using TCP, and no TCP period
  begins. The proxy refuses to start with a `ws://` gateway or with `--upstream-proxy`. It
  implies `--http3`. Only tunnels are affected; the token login still uses HTTPS over TCP.
- **`--control <PATH>` and `ws2tcp-local netstat`** show the HTTP/3 connections of a running
  proxy. With `--control`, the proxy serves a JSON snapshot on a Unix socket (mode 0600; Unix
  only), and `ws2tcp-local netstat --control <PATH>` prints each QUIC connection's addresses,
  state, RTT, open tunnels, lost packets and UDP bytes, and whether HTTP/3 is paused. `--json`
  prints the raw snapshot, and `--watch <SECONDS>` refreshes it and adds `Tx/s` and `Rx/s`.
  The table fits the terminal width. Requires `ws2tcp-local-core` 0.6.0.

## 0.5.2 - 2026-10-10

### Added

- **On Unix, sending `SIGUSR2` to a running process rebuilds the QUIC connection to the gateway.**
  All tunnels share one HTTP/3 connection, so the gateway is only resolved again once that
  connection closes. After `SIGUSR2` the next tunnel resolves the gateway and dials a new QUIC
  connection, which is useful when the gateway's address changes. Tunnels that are already
  running are not interrupted. Requires `ws2tcp-local-core` 0.5.1.

## 0.5.1 - 2026-10-10

### Fixed

- `--generate-config` now includes the `http3` option in the configuration template.

## 0.5.0 - 2026-10-08

### Added

- **`--http3`** (`http3 = true` in the config file) opens gateway tunnels as WebSocket over
  HTTP/3 (RFC 9220), falling back to HTTP/1.1 over TCP when that fails. Needs a `wss://`
  gateway and no `--upstream-proxy`. Requires `ws2tcp-local-core` 0.5.0 or later.

### Changed

- The per-request logs show the transport each gateway tunnel took (`transport="quic"` or
  `"tcp"`), and `target` carries a `tcp:` or `udp:` prefix in place of the `gateway` URL.
- `ws2tcp-local-core` is now a git submodule. Building from source needs a clone with
  submodules (`git clone --recursive`), and the Podman/Docker image is built from the
  repository root.

## 0.4.0 - 2026-09-22

### Added

- **`--socks-listen` now accepts SOCKS5 `UDP ASSOCIATE`, not only `CONNECT`.** A UDP client
  gets a local relay socket back and can send datagrams to any number of destinations within
  one association, each proxied through the gateway or connected directly by the same routing
  rules as `CONNECT`. A destination idle for 60 seconds, or the whole association once its
  control connection closes, is torn down. Requires a `ws2tcp-local-core` 0.4.0 or later, and a
  gateway (`ws2tcp-router` 0.2.0 or later) that answers `/udp:` tunnels.

## 0.3.1 - 2026-09-21

### Fixed

- `--upstream-proxy` (and `upstream_proxy` in the config file) now applies to all outgoing
  connections: the requests that a routing rule sends direct and the rule list downloads go
  through the proxy too, not only the connections to the gateway. Requires a
  `ws2tcp-local-core` 0.3.1 or later.

## 0.3.0 - 2026-09-21

### Added

- `--upstream-proxy <URL>` (and `upstream_proxy` in the config file) connects to the gateway
  through a proxy server: `http://`, `socks5h://` (the proxy resolves the gateway's hostname) or
  `socks5://` (resolved locally), optionally with `user:pass@` credentials. The tunnels, the
  startup check and the token login all use it; requests that a routing rule sends direct do
  not. An empty value turns off a proxy set in the config file. Requires a `ws2tcp-local-core`
  that has `Settings::upstream_proxy`.

## 0.2.1 - 2026-09-21

### Added

- On Unix, sending `SIGUSR1` to a running process toggles the proxy mode between `auto`
  and `global` (`kill -USR1 <pid>`). Not available on Windows. Requires a
  `ws2tcp-local-core` that has `run_proxy_with_mode_updates`.

## 0.2.0 - 2026-09-20

### Added

- `--auth-mode <token|basic>` (and `auth_mode` in the config file) chooses how the CLI
  authenticates to the gateway, one method at a time. `token`, the default, needs a
  `ws2tcp-router` with token authentication: no health check is sent, the CLI logs in once
  with the `--basic-auth` credentials, opens tunnels with a short-lived access token that
  it renews by itself in the background, and never falls back to Basic Auth (a failed
  login fails startup). `basic` is what the CLI always did, a startup health check and
  Basic Auth on every connection; it is kept for compatibility and logs a warning that it
  will be phased out. Requires the matching `ws2tcp-local-core`.

### Changed

- **The default authentication is now `token`.** Against a `ws2tcp-router` that has no
  token authentication (any version before token authentication was added), startup now
  fails with `gateway token login failed`; pass `--auth-mode basic` (or set
  `auth_mode = "basic"`) to keep the old behavior.
- **Without credentials nothing is sent at startup any more.** No `--basic-auth` means
  authentication is not enabled, so the health check is skipped and the proxy starts
  right away. Before, the health check ran and reported an unreachable gateway or a
  router that requires credentials; now those show at the first connection.
- The `X-Ws2tcp-Token` header from the health check is no longer sent on proxied
  connections (the router ignored it).

## 0.1.20 - 2026-09-19

### Added

- On startup the CLI now checks the gateway (a websocket handshake on the
  gateway root, answered by `ws2tcp-router`'s health check) before listening.
  If the gateway rejects the Basic Auth credentials (`401`), or none were
  configured but the gateway needs them, it logs what to fix and exits with
  status 1. Any other failure (unreachable, timeout, a router without the
  health check) also exits with status 1. Requires `ws2tcp-local-core` 0.1.9
  and a `ws2tcp-router` with the `/` health check (0.1.17 or later).
- The token returned by that health check (`X-Ws2tcp-Token` response header)
  is now sent as the same header on every proxied connection, together with
  the Basic Auth credentials. `ws2tcp-router` does not verify it yet.

## 0.1.19 - 2026-09-19

### Changed

- The CLI now sends `User-Agent: ws2tcp-local/<version>` on the gateway
  websocket handshake (so `ws2tcp-router` can log it), via `ws2tcp-local-core`'s
  new `Settings::add_header`, instead of `client_label` on gfwlist requests.
  Requires `ws2tcp-local-core` 0.1.8.

## 0.1.18 - 2026-09-17

### Added

- The CLI now identifies itself as `cli/0.1.18` in the `User-Agent` sent
  with gfwlist HTTP requests, via `ws2tcp-local-core`'s new
  `Settings.client_label`. Requires `ws2tcp-local-core` 0.1.7.

## 0.1.17 - 2026-09-09

### Added

- Added `--socks-listen` / `socks_listen` for an optional local SOCKS5
  (`socks5h`) proxy, sharing the same gateway, routing rules, and proxy mode
  as the existing HTTP proxy. Pass `--socks-listen` without a value to bind
  the conventional `127.0.0.1:1080`, or give it an address to override.
  Omitted entirely, no SOCKS5 listener is started. Requires
  `ws2tcp-local-core` 0.1.6.

## 0.1.16 - 2026-09-07

### Fixed

- Stopped emitting a duplicate timestamp in `journalctl` output when running
  under systemd: log lines no longer include our own timestamp when
  `JOURNAL_STREAM` is set, since journald already records one per entry.
  Interactive terminal runs are unaffected.

### Changed

- Moved logging setup (`init_logging`) from `ws2tcp-local-core` into this
  CLI, since a shared library used by multiple frontends (CLI, FFI, GUI)
  shouldn't install a process-global `tracing` subscriber on their behalf.
  Updated `ws2tcp-local-core` to 0.1.5.

## 0.1.15 - 2026-09-05

### Changed

- Updated `ws2tcp-local-core` to 0.1.4. Gfwlist is now downloaded from the
  primary mirror
  `https://wangguofang.net/raw.githubusercontent.com/gfwlist/gfwlist/refs/heads/master/gfwlist.txt`
  first, falling back to GitLab when the primary URL is unreachable.

## 0.1.14 - 2026-08-24

### Changed

- Replaced `--verify-server-certificate` with the curl-style `--insecure`
  option and enabled TLS server certificate verification by default.
- Renamed the TOML setting to `insecure` and documented all command-line
  defaults in `--help`.
- Updated `ws2tcp-local-core` to 0.1.3.

## 0.1.12 - 2026-07-27

### Fixed

- Include the embedded example configuration in Docker image builds.

## 0.1.11 - 2026-07-16

### Added

- Added `--generate-config` to print a TOML configuration template to stdout
  and exit without starting the proxy.

### Fixed

- Updated the documented container volume mount paths for broader compatibility.

## 0.1.10 - 2026-07-14

### Changed

- Updated `ws2tcp-local-core` to 0.1.2.
- Added automatic fallback to an in-memory gfwlist cache when the platform disk
  cache is not readable and writable.

## 0.1.9 - 2026-07-14

### Changed

- Changed the default local proxy listen address from `127.0.0.1:8000` to
  `127.0.0.1:3128`.
- Changed the default proxy mode from `global` to `auto`.
- Added Podman usage instructions using the published container image.
- Updated the container image to expose port 3128 and load a mounted TOML
  configuration from `/etc/ws2tcp-local/ws2tcp-local.toml` by default.

### Security

- Added non-blocking warnings when Basic Auth credentials are supplied through
  command-line arguments or the process environment, without logging the
  credentials themselves.

## 0.1.8 - 2026-07-13

### Changed

- Build the container image from the checked-out `ws2tcp-local` and `ws2tcp-local-core` sources with locked dependencies.
- Track `Cargo.lock` for reproducible application and container builds.
- Align the local Podman build context with the GitHub Actions checkout layout.

### Fixed

- Corrected the builder artifact path used by the final container image stage.
- Fixed the local container build script's shebang and made it independent of the caller's working directory.

## 0.1.5 - 2026-07-08

### Changed

- Changed auto proxy rule loading from startup-only loading to periodic hot reload.
- Added configurable rule refresh interval with `--rule-refresh-interval-secs` and `rule_refresh_interval_secs`; the default is 60 seconds.
- Kept gfwlist downloads conditional on remote `Last-Modified` changes so unchanged lists continue to use the local cache.
- Added hot reload for custom domain rules using the custom rules file modification time.
- Changed auto mode fallback behavior to route directly when rules are unavailable, while still proxying only hosts matched by loaded rules.
- Replaced active routing rules atomically on successful refresh and kept the previous active rules when refresh fails.
- Updated English and Chinese documentation plus the example TOML configuration for the new rule refresh behavior.
