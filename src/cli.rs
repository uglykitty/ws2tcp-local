use std::{net::SocketAddr, path::PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use ws2tcp_local_core::{AuthMode, Http3Mode, ProxyMode, SettingsOverrides};

pub const CONFIG_TEMPLATE: &str = include_str!("../examples/ws2tcp-local.toml");

#[derive(Debug, Parser)]
#[command(
    name = "ws2tcp-local",
    version,
    about = "Local HTTP proxy for ws2tcp-router"
)]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Print a TOML configuration template to stdout and exit.
    #[arg(long)]
    pub generate_config: bool,

    /// TOML config file path. CLI arguments override values loaded from this file.
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// Address to bind the local HTTP proxy to. Default: 127.0.0.1:3128.
    #[arg(long)]
    pub listen: Option<SocketAddr>,

    /// Also bind a local SOCKS5 (socks5h; hostnames are resolved by the remote
    /// side, not locally) proxy. Pass without a value to use 127.0.0.1:1080.
    /// Omitted entirely, no SOCKS5 listener is started.
    #[arg(long, num_args = 0..=1, default_missing_value = "127.0.0.1:1080")]
    pub socks_listen: Option<SocketAddr>,

    #[cfg_attr(
        windows,
        doc = "Capture IPv4 and IPv6 traffic (Administrator, wintun.dll next to the executable)."
    )]
    #[cfg_attr(
        target_os = "linux",
        doc = "Capture IPv4 and IPv6 traffic from other UIDs (Linux, CAP_NET_ADMIN)."
    )]
    /// TUN automatically enables DNS interception and Fake-IP.
    /// Use --proxy-mode to choose how captured traffic is forwarded.
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long)]
    pub tun: bool,

    /// Address family for synthetic Fake-IP answers only (default dual).
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long, alias = "dns-family", requires = "tun", value_enum)]
    pub fake_ip_family: Option<CliFakeIpFamily>,

    /// IPv6 address for the temporary interface (default fd53:7773:3274::1).
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long, requires = "tun")]
    pub tun_address6: Option<std::net::Ipv6Addr>,

    // Legacy flags accepted for compatibility. TUN always enables both features.
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long, hide = true, requires = "tun")]
    pub dns_hijack: bool,

    #[cfg(any(target_os = "linux", windows))]
    #[arg(long, hide = true, requires = "tun")]
    pub fake_ip: bool,

    /// Unused IPv4 address for the temporary interface.
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long, requires = "tun")]
    pub tun_address: Option<std::net::Ipv4Addr>,

    /// Disable the HTTP listener when using TUN.
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long, requires = "tun", conflicts_with = "listen")]
    pub no_http: bool,

    /// Base WebSocket gateway URL. Example: ws://1.2.3.4:8000. Default: wss://wangguofang.net/tunnel
    #[arg(long)]
    pub gateway: Option<String>,

    /// HTTP Basic auth credential for the remote WebSocket gateway, formatted as user:pass.
    /// Falls back to WS2TCP_LOCAL_BASIC_AUTH when omitted.
    #[arg(long)]
    pub basic_auth: Option<String>,

    /// How to authenticate to the gateway, one method at a time. token: no health check, log in
    /// once for a short-lived access token (needs a ws2tcp-router with token authentication).
    /// basic: a health check on startup, then Basic Auth on every connection; kept for
    /// compatibility and being phased out. Default: token.
    #[arg(long)]
    pub auth_mode: Option<CliAuthMode>,

    /// TCP read buffer size. Default: 16384 bytes.
    #[arg(long)]
    pub buffer_size: Option<usize>,

    /// Logging filter, overriding RUST_LOG. Example: ws2tcp_local=debug
    #[arg(long)]
    pub log_level: Option<String>,

    /// Custom domain rules file, one Squid dstdomain entry per line.
    #[arg(long)]
    pub custom_domain_rules: Option<PathBuf>,

    /// Rule list refresh interval in seconds. Default: 60.
    #[arg(long)]
    pub rule_refresh_interval_secs: Option<u64>,

    /// Where to download the gfwlist from in auto proxy mode. Repeat to add fallbacks, tried in
    /// order; the given list replaces the built-in one. An empty value means the built-in list.
    #[arg(long = "gfwlist-url", value_name = "URL")]
    pub gfwlist_urls: Vec<String>,

    /// Forwarding policy. global sends traffic to Router, auto uses domain rules, direct bypasses Router.
    #[cfg_attr(
        any(target_os = "linux", windows),
        doc = "Default: auto without --tun, global with --tun."
    )]
    #[cfg_attr(not(any(target_os = "linux", windows)), doc = "Default: auto.")]
    #[arg(long)]
    pub proxy_mode: Option<CliProxyMode>,

    /// Skip verification of the remote WebSocket gateway TLS server certificate. Default: disabled.
    #[arg(long)]
    pub insecure: bool,

    /// How gateway tunnels use HTTP/3 (WebSocket over QUIC, RFC 9220): off is TCP only; on, or no
    /// value, tries HTTP/3 and falls back to HTTP/1.1 over TCP when that fails; only never falls
    /// back, so tunnels fail when HTTP/3 does not work. Needs a wss:// gateway. on is ignored
    /// with --upstream-proxy, and only makes the proxy refuse to start with one. Only tunnels
    /// are affected; token login still uses HTTPS over TCP. Default: off.
    #[arg(
        long,
        value_name = "MODE",
        num_args = 0..=1,
        default_missing_value = "on"
    )]
    pub http3: Option<CliHttp3Mode>,

    /// Maximum seconds to establish a direct connection or gateway tunnel (default 10).
    #[arg(long, value_name = "SECONDS")]
    pub connect_timeout_secs: Option<u64>,

    /// Send all outgoing connections through this proxy server: http://[user:pass@]host[:port],
    /// socks5h://[user:pass@]host[:port] (the proxy resolves hostnames) or socks5://... (resolved
    /// locally). That covers the gateway, requests that a routing rule sends direct, and the
    /// rule list downloads. Pass an empty value to override a proxy from --config. Default: none.
    #[arg(long, value_name = "URL")]
    pub upstream_proxy: Option<String>,

    /// Unix socket path. While the proxy runs it listens there: `ws2tcp-local netstat`,
    /// `config` and `reset-quic` with the same --control PATH talk to it. Omitted, the proxy creates no socket and the subcommands use
    /// $XDG_RUNTIME_DIR/ws2tcp-local.sock (on macOS, when that is unset, ~/Library/Application
    /// Support/ws2tcp-local/ws2tcp-local.sock). Linux, macOS and other Unix systems only.
    #[arg(long, global = true, value_name = "PATH")]
    pub control: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Review auto-mode observations via the running proxy's control socket.
    Learn {
        #[arg(value_parser = ["list", "stats", "export", "clear"])]
        action: String,
    },
    /// Forward explicit DNS queries over UDP and TCP without changing system DNS.
    Dns {
        #[arg(long, default_value = "127.0.0.1:1053")]
        listen: SocketAddr,
        #[arg(long)]
        upstream: SocketAddr,
    },
    /// Show the HTTP/3 connections of a running proxy (started with --control), like netstat.
    Netstat {
        /// Print the snapshot as JSON instead of a table.
        #[arg(long)]
        json: bool,

        /// Print again every SECS seconds until interrupted.
        #[arg(long, value_name = "SECS")]
        watch: Option<u64>,
    },
    /// Read or change a setting of a running proxy (started with --control).
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Make a running proxy (started with --control) drop its cached HTTP/3 connection, so the
    /// next tunnel dials a new one.
    ResetQuic,
}

/// The socket the subcommands use when --control is omitted: `ws2tcp-local.sock` in
/// `$XDG_RUNTIME_DIR`, where the proxy is usually started with `--control`. macOS has no such
/// directory, so there it falls back to the folder that holds the config file,
/// `~/Library/Application Support/ws2tcp-local/`.
pub fn default_control_path() -> Option<PathBuf> {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join("ws2tcp-local.sock")),
        None => fallback_control_path(),
    }
}

#[cfg(target_os = "macos")]
fn fallback_control_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join("Library/Application Support/ws2tcp-local/ws2tcp-local.sock"))
}

#[cfg(not(target_os = "macos"))]
fn fallback_control_path() -> Option<PathBuf> {
    None
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Print a setting, or all of them when KEY is omitted.
    Get { key: Option<ConfigKey> },
    /// Change a setting for as long as the proxy runs; the config file is not touched.
    Set {
        key: ConfigKey,
        /// mode: auto, global or direct. http3: off, on (HTTP/3 first, TCP as the fallback) or only.
        value: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ConfigKey {
    /// The proxy mode.
    Mode,
    /// How tunnels use HTTP/3.
    Http3,
}

impl ConfigKey {
    pub fn name(self) -> &'static str {
        match self {
            ConfigKey::Mode => "mode",
            ConfigKey::Http3 => "http3",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliHttp3Mode {
    Off,
    On,
    Only,
}

impl From<CliHttp3Mode> for Http3Mode {
    fn from(mode: CliHttp3Mode) -> Self {
        match mode {
            CliHttp3Mode::Off => Http3Mode::Off,
            CliHttp3Mode::On => Http3Mode::Preferred,
            CliHttp3Mode::Only => Http3Mode::Only,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliAuthMode {
    Basic,
    Token,
}

impl From<CliAuthMode> for AuthMode {
    fn from(mode: CliAuthMode) -> Self {
        match mode {
            CliAuthMode::Basic => Self::Basic,
            CliAuthMode::Token => Self::Token,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliProxyMode {
    Auto,
    Global,
    Direct,
}

impl From<CliProxyMode> for ProxyMode {
    fn from(mode: CliProxyMode) -> Self {
        match mode {
            CliProxyMode::Auto => Self::Auto,
            CliProxyMode::Global => Self::Global,
            CliProxyMode::Direct => Self::Direct,
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliFakeIpFamily {
    Dual,
    Ipv4,
    Ipv6,
}

impl From<Args> for SettingsOverrides {
    fn from(args: Args) -> Self {
        Self {
            config: args.config,
            listen: args.listen,
            socks_listen: args.socks_listen,
            gateway: args.gateway,
            basic_auth: args.basic_auth,
            auth_mode: args.auth_mode.map(Into::into),
            buffer_size: args.buffer_size,
            log_level: args.log_level,
            custom_domain_rules: args.custom_domain_rules,
            rule_refresh_interval_secs: args.rule_refresh_interval_secs,
            gfwlist_urls: (!args.gfwlist_urls.is_empty()).then_some(args.gfwlist_urls),
            #[cfg(any(target_os = "linux", windows))]
            fake_ip_family: args.fake_ip_family.map(|family| {
                use ws2tcp_local_core::FakeIpFamily;
                match family {
                    CliFakeIpFamily::Dual => FakeIpFamily::Dual,
                    CliFakeIpFamily::Ipv4 => FakeIpFamily::Ipv4,
                    CliFakeIpFamily::Ipv6 => FakeIpFamily::Ipv6,
                }
            }),
            #[cfg(not(any(target_os = "linux", windows)))]
            fake_ip_family: None,
            proxy_mode: args.proxy_mode.map(Into::into),
            insecure: args.insecure,
            http3: args.http3.map(Into::into),
            connect_timeout_secs: args.connect_timeout_secs,
            upstream_proxy: args.upstream_proxy,
        }
    }
}

#[cfg(test)]
mod tests {
    use ws2tcp_local_core::Settings;

    use super::*;

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn fake_ip_family_requires_tun() {
        assert!(Args::try_parse_from(["local", "--fake-ip-family", "ipv4"]).is_err());
        for flag in ["--fake-ip-family", "--dns-family"] {
            let args = Args::try_parse_from(["local", "--tun", flag, "ipv4"]).unwrap();
            assert_eq!(
                SettingsOverrides::from(args).fake_ip_family,
                Some(ws2tcp_local_core::FakeIpFamily::Ipv4)
            );
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn tun_always_captures_both_families_without_a_scope_option() {
        let args = Args::try_parse_from(["ws2tcp-local", "--tun", "--no-http"]).unwrap();
        assert!(args.tun && args.no_http && args.socks_listen.is_none());
        for option in ["--tun-global", "--tun-route=192.0.2.9", "--tun-scope=all"] {
            assert!(Args::try_parse_from(["ws2tcp-local", "--tun", option]).is_err());
        }
        assert!(Args::try_parse_from(["ws2tcp-local", "--no-http"]).is_err());
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn tun_dns_is_automatic() {
        for flag in ["--fake-ip", "--dns-hijack"] {
            assert!(
                !<Args as clap::CommandFactory>::command()
                    .render_long_help()
                    .to_string()
                    .split_whitespace()
                    .any(|word| word == flag)
            );
            assert!(Args::try_parse_from(["ws2tcp-local", flag]).is_err());
            assert!(Args::try_parse_from(["ws2tcp-local", "--tun", flag]).is_ok());
        }
        assert!(
            Args::try_parse_from([
                "ws2tcp-local",
                "--tun",
                "--dns-hijack",
                "--dns-upstream=127.0.0.1:5300"
            ])
            .is_err()
        );
    }

    #[test]
    fn parses_generate_config_without_gateway() {
        let args = Args::try_parse_from(["ws2tcp-local", "--generate-config"]).unwrap();

        assert!(args.generate_config);
        assert!(args.gateway.is_none());
    }

    #[test]
    fn config_template_contains_required_gateway() {
        assert!(CONFIG_TEMPLATE.contains("gateway = \"wss://example.com\""));
    }

    #[test]
    fn parses_the_upstream_proxy_into_the_settings() {
        let args = Args::try_parse_from([
            "ws2tcp-local",
            "--gateway",
            "wss://example.com",
            "--upstream-proxy",
            "socks5h://user:pass@127.0.0.1:1080",
        ])
        .unwrap();
        let settings = Settings::resolve(args.into()).unwrap();
        assert_eq!(
            settings.upstream_proxy.unwrap().to_string(),
            "socks5h://127.0.0.1:1080"
        );

        let args = Args::try_parse_from([
            "ws2tcp-local",
            "--gateway",
            "wss://example.com",
            "--upstream-proxy",
            "ftp://127.0.0.1:21",
        ])
        .unwrap();
        assert!(Settings::resolve(args.into()).is_err());
    }

    #[test]
    fn repeated_gfwlist_urls_replace_the_built_in_list() {
        let args =
            Args::try_parse_from(["ws2tcp-local", "--gateway", "wss://example.com"]).unwrap();
        let settings = Settings::resolve(args.into()).unwrap();
        assert_eq!(
            settings.gfwlist_urls,
            ws2tcp_local_core::DEFAULT_GFWLIST_URLS
        );

        let args = Args::try_parse_from([
            "ws2tcp-local",
            "--gateway",
            "wss://example.com",
            "--gfwlist-url",
            "https://a.example/gfwlist.txt",
            "--gfwlist-url",
            "https://b.example/gfwlist.txt",
        ])
        .unwrap();
        let settings = Settings::resolve(args.into()).unwrap();
        assert_eq!(
            settings.gfwlist_urls,
            [
                "https://a.example/gfwlist.txt",
                "https://b.example/gfwlist.txt"
            ]
        );
    }

    #[test]
    fn help_shows_parameter_defaults() {
        let error = Args::try_parse_from(["ws2tcp-local", "--help"]).unwrap_err();
        let help = error.to_string();

        assert!(help.contains("Default: 127.0.0.1:3128"));
        assert!(help.contains("Default: 16384 bytes"));
        assert!(help.contains("Default: 60"));
        assert!(help.contains("Default: auto"));
        assert!(help.contains("Default: disabled"));
        assert!(help.contains("--upstream-proxy"));
        assert!(help.contains("--insecure"));
        assert!(help.contains("--http3"));
        assert!(!help.contains("--verify-server-certificate"));
    }

    #[test]
    fn parses_the_netstat_subcommand() {
        let args = Args::try_parse_from([
            "ws2tcp-local",
            "netstat",
            "--control",
            "/tmp/ws2tcp.sock",
            "--json",
            "--watch",
            "2",
        ])
        .unwrap();

        assert_eq!(
            args.control.as_deref(),
            Some(std::path::Path::new("/tmp/ws2tcp.sock"))
        );
        match args.command {
            Some(Command::Netstat { json, watch }) => {
                assert!(json);
                assert_eq!(watch, Some(2));
            }
            _ => panic!("expected the netstat subcommand"),
        }
    }

    #[test]
    fn running_the_proxy_needs_no_subcommand() {
        let args = Args::try_parse_from([
            "ws2tcp-local",
            "--gateway",
            "wss://example.com",
            "--control",
            "/tmp/ws2tcp.sock",
        ])
        .unwrap();

        assert!(args.command.is_none());
        assert!(args.control.is_some());
    }

    fn http3_of(extra: &[&str]) -> Http3Mode {
        let mut argv = vec!["ws2tcp-local", "--gateway", "wss://example.com"];
        argv.extend_from_slice(extra);
        let settings = Settings::resolve(Args::try_parse_from(argv).unwrap().into()).unwrap();
        settings.http3
    }

    #[test]
    fn http3_takes_off_on_or_only() {
        assert_eq!(http3_of(&[]), Http3Mode::Off);
        assert_eq!(http3_of(&["--http3", "off"]), Http3Mode::Off);
        assert_eq!(http3_of(&["--http3", "on"]), Http3Mode::Preferred);
        assert_eq!(http3_of(&["--http3=only"]), Http3Mode::Only);
        // Without a value it is on, as it was when it was a plain flag.
        assert_eq!(http3_of(&["--http3"]), Http3Mode::Preferred);
        assert_eq!(http3_of(&["--http3", "--insecure"]), Http3Mode::Preferred);
    }

    #[test]
    fn http3_only_is_no_longer_a_flag() {
        assert!(
            Args::try_parse_from([
                "ws2tcp-local",
                "--gateway",
                "wss://example.com",
                "--http3-only"
            ])
            .is_err()
        );
        assert!(
            Args::try_parse_from([
                "ws2tcp-local",
                "--gateway",
                "wss://example.com",
                "--http3=x"
            ])
            .is_err()
        );
    }
}
