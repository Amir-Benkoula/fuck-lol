//! A lossy relay between one client and the server: the spike's test network, not the product.
//! Each datagram gets a delay plus seeded jitter, and some are lost.
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Longest block on the socket, so `stop` is seen quickly.
const MAX_WAIT: Duration = Duration::from_millis(2);

pub struct RelayConfig {
    pub listen: SocketAddr,
    pub server: SocketAddr,
    pub delay_ms: u64,
    pub jitter_ms: u64,
    /// A fraction: 0.05 is 5 %.
    pub loss: f64,
    pub seed: u64,
}

impl RelayConfig {
    pub fn new(listen: SocketAddr, server: SocketAddr) -> Self {
        Self { listen, server, delay_ms: 25, jitter_ms: 50, loss: 0.05, seed: 1 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RelayReport {
    pub to_server_forwarded: u64,
    pub to_server_dropped: u64,
    pub to_server_bytes: u64,
    pub to_client_forwarded: u64,
    pub to_client_dropped: u64,
    pub to_client_bytes: u64,
}

impl RelayReport {
    pub fn forwarded(&self) -> u64 {
        self.to_server_forwarded + self.to_client_forwarded
    }
    pub fn dropped(&self) -> u64 {
        self.to_server_dropped + self.to_client_dropped
    }
    pub fn bytes(&self) -> u64 {
        self.to_server_bytes + self.to_client_bytes
    }
}

/// xorshift64 with a fixed non-zero constant for a zero state.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        // A splitmix64 step spreads a small seed over all bits (xorshift64 of 1 starts tiny).
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let state = z ^ (z >> 31);
        Rng(if state == 0 { 0x9E37_79B9_7F4A_7C15 } else { state })
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

struct Held {
    due: Instant,
    to: SocketAddr,
    bytes: Vec<u8>,
    to_server: bool,
}

pub struct Relay {
    socket: UdpSocket,
    local_addr: SocketAddr,
    config: RelayConfig,
}

impl Relay {
    pub fn bind(config: RelayConfig) -> io::Result<Relay> {
        let socket = UdpSocket::bind(config.listen)?;
        let local_addr = socket.local_addr()?;
        Ok(Relay { socket, local_addr, config })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Forwards until `stop` is set. Datagrams still held then are discarded.
    pub fn run(&mut self, stop: &AtomicBool) -> RelayReport {
        let c = &self.config;
        // One stream per direction, so a datagram's fate depends only on its place in its direction.
        let mut rng_up = Rng::new(c.seed);
        let mut rng_down = Rng::new(c.seed.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0x2545_F491_4F6C_DD1D);
        let mut report = RelayReport::default();
        let mut held: Vec<Held> = Vec::new();
        let mut client: Option<SocketAddr> = None;
        let mut buf = vec![0u8; 65536];
        while !stop.load(Ordering::SeqCst) {
            let now = Instant::now();
            held.sort_by_key(|h| h.due);
            let ready = held.iter().take_while(|h| h.due <= now).count();
            for h in held.drain(..ready) {
                if self.socket.send_to(&h.bytes, h.to).is_ok() {
                    if h.to_server {
                        report.to_server_forwarded += 1;
                        report.to_server_bytes += h.bytes.len() as u64;
                    } else {
                        report.to_client_forwarded += 1;
                        report.to_client_bytes += h.bytes.len() as u64;
                    }
                }
            }
            let wait = held.first().map_or(MAX_WAIT, |h| h.due.saturating_duration_since(now).min(MAX_WAIT));
            // A zero read timeout is an error, so wait at least 1 ms.
            let _ = self.socket.set_read_timeout(Some(wait.max(Duration::from_millis(1))));
            let (n, from) = match self.socket.recv_from(&mut buf) {
                Ok(x) => x,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
                Err(_) => continue,
            };
            let to_server = from != c.server;
            let rng = if to_server { &mut rng_up } else { &mut rng_down };
            if to_server {
                client = Some(from);
            }
            // Exactly two draws per datagram, lost or not.
            let lost = rng.unit() < c.loss;
            let jitter = Duration::from_micros((rng.unit() * (c.jitter_ms * 1000 + 1) as f64) as u64);
            let target = if to_server { Some(c.server) } else { client };
            match target {
                Some(to) if !lost => held.push(Held {
                    due: Instant::now() + Duration::from_millis(c.delay_ms) + jitter,
                    to,
                    bytes: buf[..n].to_vec(),
                    to_server,
                }),
                _ if to_server => report.to_server_dropped += 1,
                _ => report.to_client_dropped += 1,
            }
        }
        report
    }
}
