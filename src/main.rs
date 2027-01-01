use std::io::IsTerminal;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use clap::Parser;
use tokio::sync::mpsc;
use tracing::{error, warn};
use ws2tcp_local_core::{GatewayCheckError, Settings, run_proxy_with_updates};

mod cli;
mod control;
mod netstat;
#[cfg(any(target_os = "linux", windows))]
use ws2tcp_local_core::{TunConfig, run_proxy_with_tun};

fn init_logging(log_level: Option<&str>) -> Result<()> {
    let filter = match log_level {
        Some(filter) => filter.to_owned(),
        None => std::env::var("RUST_LOG").unwrap_or_else(|_| "ws2tcp_local=info".to_owned()),
    };

    // When systemd captures our stdout/stderr into the journal (StandardOutput=journal,
    // the default since systemd 246), it sets JOURNAL_STREAM and journalctl already
    // prepends its own reception timestamp to every line. Emitting our own timestamp too
    // would show up as a duplicate, so drop it in that case; interactive terminal runs
    // keep the timestamp since JOURNAL_STREAM won't be set there.
    let running_under_systemd_journal = std::env::var_os("JOURNAL_STREAM").is_some();

    // fmt() writes to stdout; only emit ANSI colors when it is a terminal and NO_COLOR
    // (https://no-color.org) is not set, so redirected files and the journal stay clean.
    let use_ansi = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();

    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(use_ansi);
    let init_result = if running_under_systemd_journal {
        builder.without_time().try_init()
    } else {
        builder.try_init()
    };

    init_result.map_err(|err| anyhow!("failed to initialize logging: {err}"))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = cli::Args::parse();
    if args.generate_config {
        print!("{}", cli::CONFIG_TEMPLATE);
        return Ok(());
    }

    if let Some(command) = &args.command {
        let control_path = || {
            args.control
                .clone()
                .or_else(cli::default_control_path)
                .ok_or_else(|| {
                    anyhow!("this command needs --control PATH, the socket of the running proxy")
                })
        };
        return match command {
            cli::Command::Dns { listen, upstream } => {
                eprintln!("DNS UDP/TCP {listen} -> {upstream}");
                ws2tcp_local_core::run_dns_forwarder(*listen, *upstream, shutdown()).await
            }
            cli::Command::Netstat { json, watch } => {
                netstat::run(&control_path()?, *json, *watch).await
            }
            cli::Command::Learn { action } => {
                let reply = control::request(&control_path()?, &format!("learn {action}")).await?;
                if let Some(error) = reply.strip_prefix("error: ") {
                    anyhow::bail!("{}", error.trim())
                }
                print!("{reply}");
                Ok(())
            }
            cli::Command::Config { action } => {
                let command = match action {
                    cli::ConfigAction::Get { key: None } => "get".to_owned(),
                    cli::ConfigAction::Get { key: Some(key) } => format!("get {}", key.name()),
                    cli::ConfigAction::Set { key, value } => {
                        format!("set {} {}", key.name(), value)
                    }
                };
                let reply = control::request(&control_path()?, &command).await?;
                print!("{reply}");
                if reply.starts_with("error") {
                    std::process::exit(1);
                }
                Ok(())
            }
            cli::Command::ResetQuic => {
                print!(
                    "{}",
                    control::request(&control_path()?, "reset-quic").await?
                );
                Ok(())
            }
        };
    }

    #[cfg(any(target_os = "linux", windows))]
    let tun_config = args.tun.then(|| {
        let defaults = TunConfig::default();
        TunConfig {
            address: args.tun_address.unwrap_or(defaults.address),
            address6: args.tun_address6.unwrap_or(defaults.address6),
            enable_http: !args.no_http,
            ..defaults
        }
    });
    let control_path = args.control.clone();
    let basic_auth_from_cli = args.basic_auth.is_some();
    let default_mode = ws2tcp_local_core::ProxyMode::Auto;
    #[cfg(any(target_os = "linux", windows))]
    let default_mode = if args.tun {
        ws2tcp_local_core::ProxyMode::Global
    } else {
        default_mode
    };
    let mut settings = Settings::resolve_with_default_mode(args.into(), default_mode)?;
    settings.add_header(
        "User-Agent",
        &format!("ws2tcp-local/{}", env!("CARGO_PKG_VERSION")),
    )?;
    let basic_auth_from_environment = !basic_auth_from_cli
        && settings.basic_auth.is_none()
        && std::env::var("WS2TCP_LOCAL_BASIC_AUTH").is_ok();

    init_logging(settings.log_level.as_deref())?;
    warn_if_basic_auth_may_leak(basic_auth_from_cli, basic_auth_from_environment);

    let (mode_updates_tx, mode_updates_rx) = mpsc::unbounded_channel();
    let (http3_updates_tx, http3_updates_rx) = mpsc::unbounded_channel();
    let controller = Arc::new(control::Controller::new(
        &settings,
        mode_updates_tx,
        http3_updates_tx,
    ));
    let _control = match control_path {
        Some(path) => Some(control::serve(path, controller)?),
        None => None,
    };

    let result = async {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(config) = tun_config {
            return run_proxy_with_tun(
                settings,
                config,
                shutdown(),
                mode_updates_rx,
                http3_updates_rx,
            )
            .await;
        }
        run_proxy_with_updates(settings, shutdown(), mode_updates_rx, http3_updates_rx).await
    }
    .await;

    // The gateway is checked before anything is served; tell the user what to fix and exit
    // instead of starting a proxy that could not tunnel anything.
    if let Err(err) = &result
        && let Some(check_error) = err.downcast_ref::<GatewayCheckError>()
    {
        error!("{check_error}");
        std::process::exit(1);
    }

    result
}

fn warn_if_basic_auth_may_leak(basic_auth_from_cli: bool, basic_auth_from_environment: bool) {
    if basic_auth_from_cli {
        warn!(
            "Basic Auth credentials supplied with --basic-auth may be exposed in shell history and process arguments; continuing startup"
        );
    } else if basic_auth_from_environment {
        warn!(
            "Basic Auth credentials supplied through WS2TCP_LOCAL_BASIC_AUTH may be exposed in shell history or the process environment; continuing startup"
        );
    }
}

async fn shutdown() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = term.recv() => (),
            _ = tokio::signal::ctrl_c() => (),
        }
        return;
    }
    #[cfg(windows)]
    if let Ok(mut interrupt) = tokio::signal::windows::ctrl_break() {
        tokio::select! {
            _ = interrupt.recv() => (),
            _ = tokio::signal::ctrl_c() => (),
        }
        return;
    }
    if let Err(err) = tokio::signal::ctrl_c().await {
        warn!(error = %err, "failed to listen for Ctrl+C");
    }
}
