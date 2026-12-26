use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use tokio::io::{Interest, unix::AsyncFd};

fn ip(args: &[&str]) -> Result<()> {
    let status = Command::new("ip")
        .args(args)
        .status()
        .context("run ip (iproute2)")?;
    ensure!(status.success(), "ip {} failed: {status}", args.join(" "));
    Ok(())
}

pub(super) fn open(address: Ipv4Addr, address6: Ipv6Addr, fake_ip: bool) -> Result<Device> {
    ensure!(
        !address.is_unspecified()
            && !address.is_loopback()
            && !address.is_multicast()
            && !address.is_broadcast(),
        "invalid TUN address {address}"
    );
    ensure!(
        !address6.is_unspecified()
            && !address6.is_loopback()
            && !address6.is_multicast()
            && !address6.is_unicast_link_local()
            && address6.to_ipv4_mapped().is_none(),
        "invalid IPv6 TUN address {address6}"
    );
    if fake_ip {
        for (family, prefix) in [("-4", "198.18.0.0/15"), ("-6", super::fake::PREFIX6)] {
            let conflicts = inspect(family, &["route", "show", "table", "all", "root", prefix])?;
            ensure!(
                conflicts.is_empty(),
                "Fake-IP pool {prefix} overlaps existing routes"
            );
        }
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
    ip(&["link", "set", "dev", &name, "addrgenmode", "none"])?;
    ip(&["link", "set", "dev", &name, "mtu", "1500", "up"])?;
    ip(&[
        "-6",
        "addr",
        "add",
        &format!("{address6}/128"),
        "dev",
        &name,
        "nodad",
        "noprefixroute",
    ])?;
    // Each policy owns its rules. Failure on the second family rolls back the first.
    let device = AsyncFd::new(tun)?;
    let policy = [
        Policy::install(&name, address.into())?,
        Policy::install(&name, address6.into())?,
    ];
    Ok(Device {
        _policy: policy,
        device,
    })
}

pub(super) struct Device {
    _policy: [Policy; 2],
    device: AsyncFd<File>,
}

impl super::PacketDevice for Device {
    async fn receive(&self, packet: &mut [u8]) -> std::io::Result<usize> {
        self.device
            .async_io(Interest::READABLE, |mut f| f.read(packet))
            .await
    }

    async fn send(&self, packet: &[u8]) -> std::io::Result<usize> {
        self.device
            .async_io(Interest::WRITABLE, |mut f| f.write(packet))
            .await
    }
}

const TABLE: &str = "20265";

fn family(address: IpAddr) -> (&'static str, u8) {
    if address.is_ipv6() {
        ("-6", 128)
    } else {
        ("-4", 32)
    }
}

fn inspect(family: &str, args: &[&str]) -> Result<Vec<serde_json::Value>> {
    let out = Command::new("ip")
        .args([family, "-j", "-N"])
        .args(args)
        .output()?;
    ensure!(
        out.status.success(),
        "cannot inspect {family} routing state"
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

// Keep the local table first. The service UID bypasses interception, including
// resolver lookups, QUIC, rule downloads and new addresses after DNS rotation.
struct Policy {
    family: &'static str,
    rules: Vec<Vec<String>>,
}

impl Policy {
    fn install(name: &str, address: IpAddr) -> Result<Self> {
        let (family, bits) = family(address);
        let rules = inspect(family, &["rule", "show"])?;
        let routes = inspect(family, &["route", "show", "table", "all"])?;
        // SAFETY: geteuid takes no arguments and does not modify process state.
        let uid = unsafe { libc::geteuid() };
        let in_table = |r: &serde_json::Value| r["table"] == TABLE || r["table"] == 20265;
        ensure!(
            !routes.iter().any(in_table),
            "TUN policy table 20265 already in use"
        );
        // SIGKILL removes the TUN and its routes, but not ip rules. Only adopt
        // exact matches tagged by this application, and only with an empty table.
        let expected = [
            serde_json::json!({"priority":8999,"src":address,"table":TABLE,"protocol":"247"}),
            serde_json::json!({"priority":9000,"not":null,"src":"all","uid_start":uid,
                               "uid_end":uid,"table":TABLE,"protocol":"247"}),
        ];
        let mut stale = [false; 2];
        for rule in rules
            .iter()
            .filter(|r| in_table(r) || matches!(r["priority"].as_u64(), Some(8999 | 9000)))
        {
            let index = expected
                .iter()
                .position(|e| e == rule)
                .context("TUN policy table 20265 or priority 8999/9000 already in use")?;
            ensure!(!stale[index], "duplicate TUN policy rule");
            stale[index] = true;
        }
        let mut policy = Self {
            family,
            rules: Vec::new(),
        };
        ip(&[
            family,
            "route",
            "add",
            "table",
            TABLE,
            "default",
            "dev",
            name,
            "src",
            &address.to_string(),
        ])?;
        // Preserve the reverse path check for packets received from the TUN.
        policy.add(
            stale[0],
            &[
                "priority",
                "8999",
                "from",
                &format!("{address}/{bits}"),
                "lookup",
                TABLE,
            ],
        )?;
        policy.add(
            stale[1],
            &[
                "priority",
                "9000",
                "not",
                "uidrange",
                &format!("{uid}-{uid}"),
                "lookup",
                TABLE,
            ],
        )?;
        tracing::info!(uid, "TUN bypasses sockets owned by this UID");
        Ok(policy)
    }

    fn add(&mut self, exists: bool, args: &[&str]) -> Result<()> {
        let args = [args, &["protocol", "247"]].concat();
        if !exists {
            ip(&[&[self.family, "rule", "add"][..], &args].concat())?;
        }
        self.rules
            .push(args.iter().map(|s| s.to_string()).collect());
        Ok(())
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        for rule in self.rules.iter().rev() {
            let mut args = vec![self.family, "rule", "del"];
            args.extend(rule.iter().map(String::as_str));
            if let Err(err) = ip(&args) {
                tracing::warn!(%err, "failed to remove TUN policy rule");
            }
        }
    }
}
