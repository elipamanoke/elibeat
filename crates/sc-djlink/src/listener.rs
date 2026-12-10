//! UDP reception (and optional announcement) on the Pro DJ Link ports.

use crate::packets::{self, Packet};
use crate::state::MasterMode;
use crossbeam_channel::Sender;
use sc_types::MonoNs;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DjLinkConfig {
    pub enabled: bool,
    /// Local address to bind (0.0.0.0 = all interfaces).
    pub bind: Ipv4Addr,
    /// Only accept packets from this subnet (interface selection), e.g. "169.254.0.0/16".
    pub accept_subnet: Option<String>,
    pub port_announce: u16,
    pub port_beat: u16,
    pub port_status: u16,
    pub master: MasterMode,
    /// Network + player latency compensation, ms.
    pub latency_ms: f64,
    /// Opt-in: announce as a virtual player to receive status packets.
    pub announce: bool,
    pub announce_device_number: u8,
    pub announce_name: String,
    /// Interface IP used in the announcement (required when `announce`).
    pub announce_ip: Option<Ipv4Addr>,
}

impl Default for DjLinkConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bind: Ipv4Addr::UNSPECIFIED,
            accept_subnet: None,
            port_announce: packets::PORT_ANNOUNCE,
            port_beat: packets::PORT_BEAT,
            port_status: packets::PORT_STATUS,
            master: MasterMode::Auto,
            latency_ms: 1.0,
            announce: false,
            announce_device_number: 7,
            announce_name: "SYNC CORE".into(),
            announce_ip: None,
        }
    }
}

/// A received packet, timestamped on arrival.
#[derive(Debug, Clone)]
pub struct Received {
    pub recv_ns: MonoNs,
    pub src: SocketAddr,
    pub packet: Packet,
}

#[derive(Debug, Default)]
pub struct ListenerStats {
    pub packets: AtomicU64,
    pub rejected: AtomicU64,
}

pub struct DjLinkListener {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    pub stats: Arc<ListenerStats>,
    /// Actually bound ports (announce, beat, status) – useful with port 0 in tests.
    pub bound: [u16; 3],
    pub errors: Vec<String>,
}

fn parse_subnet(s: &str) -> Option<(u32, u32)> {
    let (ip, bits) = s.split_once('/')?;
    let ip: Ipv4Addr = ip.parse().ok()?;
    let bits: u32 = bits.parse().ok()?;
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits.min(32))
    };
    Some((u32::from(ip) & mask, mask))
}

fn bind(addr: Ipv4Addr, port: u16) -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(all(unix, not(target_os = "solaris")))]
    s.set_reuse_port(true)?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddrV4::new(addr, port).into())?;
    let u: UdpSocket = s.into();
    u.set_read_timeout(Some(Duration::from_millis(200)))?;
    Ok(u)
}

impl DjLinkListener {
    /// Start receiving. Ports that can't be bound are reported in `errors`
    /// (e.g. another DJ-Link application already owns them without SO_REUSEADDR).
    pub fn start(cfg: &DjLinkConfig, tx: Sender<Received>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(ListenerStats::default());
        let filter = cfg.accept_subnet.as_deref().and_then(parse_subnet);
        let mut threads = Vec::new();
        let mut bound = [0u16; 3];
        let mut errors = Vec::new();
        let mut announce_sock = None;
        for (i, port) in [cfg.port_announce, cfg.port_beat, cfg.port_status]
            .into_iter()
            .enumerate()
        {
            match bind(cfg.bind, port) {
                Ok(sock) => {
                    bound[i] = sock.local_addr().map(|a| a.port()).unwrap_or(port);
                    if i == 0 {
                        announce_sock = sock.try_clone().ok();
                    }
                    let (tx, stop, stats) = (tx.clone(), stop.clone(), stats.clone());
                    threads.push(
                        std::thread::Builder::new()
                            .name(format!("sc-djlink-{port}"))
                            .spawn(move || {
                                // Receive time stamps are beat times: wake promptly.
                                sc_time::set_timing_thread();
                                recv_loop(sock, tx, stop, stats, filter)
                            })
                            .expect("spawn"),
                    );
                }
                Err(e) => errors.push(format!("UDP port {port}: {e}")),
            }
        }
        if cfg.announce {
            match (announce_sock, cfg.announce_ip) {
                (Some(sock), Some(ip)) => {
                    let (stop, dev, name, port) = (
                        stop.clone(),
                        cfg.announce_device_number,
                        cfg.announce_name.clone(),
                        cfg.port_announce,
                    );
                    threads.push(
                        std::thread::Builder::new()
                            .name("sc-djlink-announce".into())
                            .spawn(move || announce_loop(sock, stop, dev, name, ip, port))
                            .expect("spawn"),
                    );
                }
                _ => errors.push("announce mode needs announce_ip and port 50000".into()),
            }
        }
        for e in &errors {
            tracing::warn!("DJ Link: {e}");
        }
        Self {
            stop,
            threads,
            stats,
            bound,
            errors,
        }
    }
}

fn recv_loop(
    sock: UdpSocket,
    tx: Sender<Received>,
    stop: Arc<AtomicBool>,
    stats: Arc<ListenerStats>,
    filter: Option<(u32, u32)>,
) {
    let mut buf = [0u8; 2048];
    while !stop.load(Ordering::Relaxed) {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                // Timestamp first: this is the beat time reference.
                let recv_ns = sc_time::now_ns();
                if let (Some((net, mask)), IpAddr::V4(ip)) = (filter, src.ip())
                    && u32::from(ip) & mask != net
                {
                    stats.rejected.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                match packets::parse(&buf[..n]) {
                    Some(packet) => {
                        stats.packets.fetch_add(1, Ordering::Relaxed);
                        if tx
                            .send(Received {
                                recv_ns,
                                src,
                                packet,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    None => {
                        stats.rejected.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => {
                tracing::warn!("DJ Link receive error: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn announce_loop(
    sock: UdpSocket,
    stop: Arc<AtomicBool>,
    dev: u8,
    name: String,
    ip: Ipv4Addr,
    port: u16,
) {
    let o = ip.octets();
    // Locally administered MAC derived from the IP (as other open implementations do).
    let mac = [0x02, 0x53, o[0], o[1], o[2], o[3]];
    let pkt = packets::build_keepalive(dev, &name, mac, ip, 1);
    let dst = SocketAddrV4::new(Ipv4Addr::BROADCAST, port);
    while !stop.load(Ordering::Relaxed) {
        if let Err(e) = sock.send_to(&pkt, dst) {
            tracing::warn!("DJ Link announce failed: {e}");
        }
        for _ in 0..15 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for DjLinkListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn subnet_filter() {
        let (net, mask) = super::parse_subnet("169.254.0.0/16").unwrap();
        assert_eq!(
            u32::from(std::net::Ipv4Addr::new(169, 254, 3, 4)) & mask,
            net
        );
        assert_ne!(
            u32::from(std::net::Ipv4Addr::new(192, 168, 1, 4)) & mask,
            net
        );
    }
}

/// An IPv4 network interface, for the adapter selection in the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NetInterface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub prefix_len: u8,
    /// Link-local (169.254/16) interfaces are typical for direct DJ setups.
    pub link_local: bool,
}

/// List the machine's IPv4 interfaces (loopback excluded).
pub fn list_interfaces() -> Vec<NetInterface> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => Some(NetInterface {
                name: i.name.clone(),
                ip: v4.ip,
                prefix_len: u32::from(v4.netmask).count_ones() as u8,
                link_local: v4.ip.is_link_local(),
            }),
            _ => None,
        })
        .collect()
}
