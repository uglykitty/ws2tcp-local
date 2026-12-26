use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use netstack_smoltcp::StackBuilder;
use tokio::{io::unix::AsyncFd, sync::mpsc, task::JoinSet};
use ws2tcp_local_core::service::GatewayForwarder;

fn ip(args: &[&str]) -> Result<()> {
    let status = Command::new("ip")
        .args(args)
        .status()
        .context("run ip (iproute2)")?;
    ensure!(status.success(), "ip {} failed: {status}", args.join(" "));
    Ok(())
}

fn open(address: Ipv4Addr, routes: &[Ipv4Addr]) -> Result<AsyncFd<File>> {
    ensure!(
        !address.is_unspecified()
            && !address.is_loopback()
            && !address.is_multicast()
            && !address.is_broadcast(),
        "invalid TUN address {address}"
    );
    for &dst in routes {
        ensure!(
            !dst.is_unspecified()
                && !dst.is_loopback()
                && !dst.is_multicast()
                && !dst.is_broadcast()
                && dst != address,
            "invalid TUN destination {dst}"
        );
    }
    let tun = OpenOptions::new()
        .custom_flags(libc::O_NONBLOCK)
        .read(true)
        .write(true)
        .open("/dev/net/tun")
        .context("open Linux TUN device")?;
    // SAFETY: a zeroed ifreq is valid. An empty name asks Linux for a fresh tun%d.
    let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
    req.ifr_ifru.ifru_flags = (libc::IFF_TUN | libc::IFF_NO_PI | libc::IFF_TUN_EXCL) as _;
    // SAFETY: tun is open and req is writable for the full TUNSETIFF call.
    if unsafe { libc::ioctl(tun.as_raw_fd(), libc::TUNSETIFF, &mut req) } < 0 {
        return Err(std::io::Error::last_os_error()).context("create TUN (requires CAP_NET_ADMIN)");
    }
    let name: String = req
        .ifr_name
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8 as char)
        .collect();
    ip(&["addr", "add", &format!("{address}/32"), "dev", &name])?;
    ip(&["link", "set", "dev", &name, "mtu", "1500", "up"])?;
    for dst in routes {
        ip(&["route", "add", &format!("{dst}/32"), "dev", &name])?;
    }
    // Closing the last descriptor removes this nonpersistent interface and its routes.
    Ok(AsyncFd::new(tun)?)
}

const MAX_FLOWS: usize = 1024;
type Flow = (SocketAddr, SocketAddr);

pub async fn run(
    address: Ipv4Addr,
    routes: Vec<Ipv4Addr>,
    gateway: GatewayForwarder,
) -> Result<()> {
    for hop in gateway.next_hops().await? {
        if let std::net::IpAddr::V4(ip) = hop.ip().to_canonical() {
            ensure!(
                ip != address && !routes.contains(&ip),
                "TUN would capture gateway or upstream {ip}"
            );
        }
    }
    let (stack, runner, udp, tcp) = StackBuilder::default()
        .mtu(1500)
        .enable_tcp(true)
        .enable_udp(true)
        .build()?;
    let mut runner = runner.context("missing TCP runner")?;
    let mut tcp = tcp.context("missing TCP listener")?;
    let (mut datagrams, mut replies) = udp.context("missing UDP socket")?.split();
    let (mut sink, mut packets) = stack.split();
    let dev = open(address, &routes)?;
    tracing::info!(%address, ?routes, "TUN forwarding to gateway");
    let mut buf = vec![0; 65535];
    let input = async {
        loop {
            let n = dev
                .async_io(tokio::io::Interest::READABLE, |mut f| f.read(&mut buf))
                .await?;
            ensure!(n > 0, "TUN closed");
            sink.send(buf[..n].to_vec()).await?;
        }
    };
    let output = async {
        while let Some(packet) = packets.next().await {
            let packet = packet?;
            let n = dev
                .async_io(tokio::io::Interest::WRITABLE, |mut f| f.write(&packet))
                .await?;
            ensure!(n == packet.len(), "short TUN write");
        }
        bail!("stack output closed")
    };
    tokio::pin!(input, output);
    let mut flows = HashMap::<Flow, mpsc::Sender<Vec<u8>>>::new();
    let (tx, mut rx) = mpsc::channel(256);
    // Keep draining stack output while the UDP writer waits for capacity.
    let udp_output = async {
        while let Some(reply) = rx.recv().await {
            replies.send(reply).await?;
        }
        bail!("UDP reply channel closed")
    };
    tokio::pin!(udp_output);
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            result = &mut runner => { result?; bail!("TCP runner stopped") }
            result = &mut input => return result,
            result = &mut output => return result,
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                let (flow, result): (Option<Flow>, Result<()>) = result?;
                if let Some(key) = flow && flows.get(&key).is_some_and(|sender| sender.is_closed()) {
                    flows.remove(&key);
                }
                if let Err(err) = result {
                    tracing::warn!(error = %format_args!("{err:#}"), "TUN flow ended");
                }
            }
            Some((stream, _, dst)) = tcp.next() => {
                if tasks.len() < MAX_FLOWS {
                    let gateway = gateway.clone();
                    tasks.spawn(async move { (None, gateway.tcp(stream, dst).await) });
                }
            }
            Some((data, src, dst)) = datagrams.next() => {
                let key = (src, dst);
                if flows.get(&key).is_none_or(mpsc::Sender::is_closed) {
                    if tasks.len() >= MAX_FLOWS { continue; }
                    let (sender, inbound) = mpsc::channel(32);
                    flows.insert(key, sender);
                    let gateway = gateway.clone();
                    let tx = tx.clone();
                    tasks.spawn(async move {
                        let result = gateway.udp(dst, inbound, |bytes| async {
                            tx.send((bytes, dst, src)).await?;
                            Ok(())
                        }).await;
                        (Some(key), result)
                    });
                }
                // Congestion in one UDP session must not stall unrelated flows.
                let _ = flows[&key].try_send(data);
            }
            result = &mut udp_output => return result,
        }
    }
}
