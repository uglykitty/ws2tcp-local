mod fake;
mod linux;
mod resolver;
use resolver::Resolver;

use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use netstack_smoltcp::StackBuilder;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
};
use tokio::{sync::mpsc, task::JoinSet};
use ws2tcp_local_core::service::{GatewayForwarder, TunTarget};

// Packet boundaries are preserved. Platforms own interface setup, bypass and cleanup.
trait PacketDevice {
    async fn receive(&self, packet: &mut [u8]) -> std::io::Result<usize>;
    async fn send(&self, packet: &[u8]) -> std::io::Result<usize>;
}

const MAX_FLOWS: usize = 1024;
type Flow = (SocketAddr, SocketAddr);

pub struct Config {
    pub address: Ipv4Addr,
    pub routes: Vec<Ipv4Addr>,
    pub global: bool,
    pub upstream: Option<SocketAddr>,
    pub fake_ip: bool,
}

pub async fn run(config: Config, gateway: GatewayForwarder) -> Result<()> {
    let Config {
        address,
        routes,
        global,
        upstream,
        fake_ip,
    } = config;
    let resolver = upstream
        .map(|server| Resolver::new(server, fake_ip, address))
        .transpose()?;
    for hop in gateway.next_hops().await? {
        if let std::net::IpAddr::V4(ip) = hop.ip().to_canonical() {
            ensure!(
                ip != address && !routes.contains(&ip) && !(fake_ip && fake::contains(ip.into())),
                "TUN would capture gateway or upstream {ip}"
            );
        }
    }
    let dev = linux::open(address, &routes, global, fake_ip)?;
    tracing::info!(%address, ?routes, global, "TUN forwarding to gateway");
    serve(dev, gateway, global, resolver).await
}

// Explicit host routes always proxy. Global capture can also send traffic direct,
// because the platform excludes our outbound sockets from capture.
async fn target(
    gateway: &GatewayForwarder,
    global: bool,
    dst: SocketAddr,
    resolver: Option<&Resolver>,
    name: Option<&str>,
) -> Result<TunTarget> {
    if let Some(host) = name {
        if gateway.should_proxy(host) {
            return Ok(TunTarget::Domain(host.to_owned(), dst.port()));
        }
        let ip = resolver
            .context("missing DNS upstream")?
            .real_ip(host)
            .await?;
        return Ok(TunTarget::Direct(SocketAddr::new(ip.into(), dst.port())));
    }
    if global && !gateway.should_proxy(&dst.ip().to_string()) {
        return Ok(TunTarget::Direct(dst));
    }
    Ok(TunTarget::Gateway(dst))
}

async fn serve(
    dev: impl PacketDevice,
    gateway: GatewayForwarder,
    global: bool,
    resolver: Option<Resolver>,
) -> Result<()> {
    let (stack, runner, udp, tcp) = StackBuilder::default()
        .mtu(1500)
        .enable_tcp(true)
        .enable_udp(true)
        .build()?;
    let mut runner = runner.context("missing TCP runner")?;
    let mut tcp = tcp.context("missing TCP listener")?;
    let (mut datagrams, mut replies) = udp.context("missing UDP socket")?.split();
    let (mut sink, mut packets) = stack.split();
    let mut buf = vec![0; 65535];
    let input = async {
        loop {
            let n = dev.receive(&mut buf).await?;
            ensure!(n > 0, "TUN closed");
            sink.send(buf[..n].to_vec()).await?;
        }
    };
    let output = async {
        while let Some(packet) = packets.next().await {
            let packet = packet?;
            let n = dev.send(&packet).await?;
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
                    let dns = resolver.clone();
                    tasks.spawn(async move {
                        let result = async {
                            if let Some(dns) = &dns && dst.port() == 53 {
                                return dns.tcp(stream).await;
                            }
                            let lease = dns.as_ref().map(|d| d.lease(dst)).transpose()?.flatten();
                            let route = target(&gateway, global, dst, dns.as_ref(), lease.as_deref()).await?;
                            gateway.tcp(stream, route).await
                        }.await;
                        (None, result)
                    });
                }
            }
            Some((data, src, dst)) = datagrams.next() => {
                if let Some(dns) = &resolver && dst.port() == 53 {
                    if tasks.len() < MAX_FLOWS {
                        let dns = dns.clone();
                        let tx = tx.clone();
                        tasks.spawn(async move {
                            let result = async {
                                let reply = dns.answer(&data, false).await?;
                                tx.send((reply, dst, src)).await?;
                                Ok(())
                            }.await;
                            (None, result)
                        });
                    }
                    continue;
                }
                let key = (src, dst);
                if flows.get(&key).is_none_or(mpsc::Sender::is_closed) {
                    if tasks.len() >= MAX_FLOWS { continue; }
                    let (sender, inbound) = mpsc::channel(32);
                    flows.insert(key, sender);
                    let gateway = gateway.clone();
                    let tx = tx.clone();
                    let dns = resolver.clone();
                    tasks.spawn(async move {
                        let result = async {
                            let lease = dns.as_ref().map(|d| d.lease(dst)).transpose()?.flatten();
                            let route = target(&gateway, global, dst, dns.as_ref(), lease.as_deref()).await?;
                            gateway.udp(route, inbound, |bytes| async {
                                tx.send((bytes, dst, src)).await?;
                                Ok(())
                            }).await
                        }.await;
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
