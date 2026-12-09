//! The server side of the transport. Rules: TRANSPORT.md, "Checks on receive" and the handshake.
use std::hash::Hasher;
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use prost::Message;
use siphasher::sip::SipHasher24;
use socket2::{Domain, Protocol, Socket, Type};

use crate::{
    padding_len, Champion, ClientDatagram, Point, Pong, ServerDatagram, Snapshot, Welcome,
    MAX_CHAMPIONS, MAX_COMMANDS_PER_INPUT, MAX_DATAGRAM, MAX_INPUTS_PER_DATAGRAM, MAX_NAME_BYTES,
    MAX_SLOTS, PROTOCOL_ID, PROTOCOL_VERSION, TICK_RATE, TIMEOUT,
};

const RECV_BUFFER_REQUEST: usize = 1 << 20;
/// After this many receive errors in a row, this tick stops draining (C15).
const MAX_RECV_ERRORS_IN_A_ROW: u32 = 64;
const DISCONNECT_COPIES: usize = 5;

pub struct ServerConfig {
    pub bind: SocketAddr,
    /// How often the cookie secret changes. A cookie lives for one to two periods.
    pub secret_rotation: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self { bind: ([127, 0, 0, 1], 7777).into(), secret_rotation: Duration::from_secs(120) }
    }
}

/// Everything the server counts. Drops are counted per reason; see `malformed_dropped`.
#[derive(Clone, Debug)]
pub struct ServerReport {
    /// Inputs applied.
    pub inputs: u64,
    /// True while every applied input had `client_seq` = the previous applied one + 1, from 1.
    /// Computed when an input is applied. It stays true under the current apply rule and would
    /// catch a change to that rule.
    pub in_order: bool,
    /// Inputs skipped because their `client_seq` was already applied (expected under redundancy).
    pub duplicates: u64,
    pub dropped_size: u64,
    pub dropped_decode: u64,
    pub dropped_protocol_id: u64,
    /// The address-and-cookie check: unknown address without a padded `hello`, full server,
    /// cookie 0 from a slot's address, wrong cookie.
    pub dropped_cookie: u64,
    pub dropped_caps: u64,
    pub challenge_replies: u64,
    pub welcomes_sent: u64,
    /// Server datagrams sent to confirmed slots (each carries a snapshot).
    pub snapshots_sent: u64,
    pub pongs_sent: u64,
    pub disconnects_sent: u64,
    pub pending_slots: usize,
    pub confirmed_slots: usize,
    pub slots_created: u64,
    pub slots_confirmed: u64,
    pub slots_timed_out: u64,
    pub slots_disconnected: u64,
    /// Every datagram read from the socket, whatever its fate.
    pub datagrams_read: u64,
    pub recv_errors: u64,
    pub sends_refused_size: u64,
    /// Sends that failed, almost always because the socket would block.
    pub sends_dropped: u64,
    pub ticks: u64,
    /// Receive buffer the OS granted, in bytes.
    pub recv_buffer: usize,
}

impl ServerReport {
    pub fn malformed_dropped(&self) -> u64 {
        self.dropped_size
            + self.dropped_decode
            + self.dropped_protocol_id
            + self.dropped_cookie
            + self.dropped_caps
    }
}

struct Slot {
    addr: SocketAddr,
    cookie: u64,
    confirmed: bool,
    last_rx: Duration,
    /// A `hello` arrived since the last tick: a pending slot answers with one `welcome`.
    hello_seen: bool,
    last_applied: u32,
    /// Newest ping received since the last tick.
    ping: Option<u64>,
}

struct Secrets {
    current: [u8; 16],
    previous: [u8; 16],
    since: Option<Duration>,
}

fn random_secret() -> [u8; 16] {
    let mut s = [0u8; 16];
    getrandom::fill(&mut s).expect("the OS random source failed");
    s
}

impl Secrets {
    fn rotate(&mut self, now: Duration, period: Duration) {
        let Some(since) = self.since else {
            self.since = Some(now);
            return;
        };
        let elapsed = now.saturating_sub(since);
        if elapsed >= period * 2 {
            // No secret may outlive two periods, even after one long jump.
            self.current = random_secret();
            self.previous = random_secret();
            self.since = Some(now);
        } else if elapsed >= period {
            self.previous = self.current;
            self.current = random_secret();
            self.since = Some(since + period);
        }
    }
}

/// SipHash-2-4 of the client's IP, port and nonce. 0 means "no cookie", so it is never returned.
fn cookie_for(secret: &[u8; 16], addr: SocketAddr, nonce: u64) -> u64 {
    let mut h = SipHasher24::new_with_key(secret);
    match addr.ip() {
        std::net::IpAddr::V4(ip) => {
            h.write(&[4]);
            h.write(&ip.octets());
        }
        std::net::IpAddr::V6(ip) => {
            h.write(&[6]);
            h.write(&ip.octets());
        }
    }
    h.write(&addr.port().to_le_bytes());
    h.write(&nonce.to_le_bytes());
    h.finish().max(1)
}

/// Raw Q32.32: 1.0 is `1 << 32`.
const UNIT: i64 = 1 << 32;
const WORLD_SIZE: i64 = 100 * UNIT;
/// A quarter unit per axis per tick.
const STEP: i64 = UNIT / 4;

struct Walker {
    x: i64,
    y: i64,
    tx: i64,
    ty: i64,
}

/// Ten champions walking between random targets, so every snapshot differs.
struct World {
    walkers: Vec<Walker>,
    rng: u64,
    tick: u64,
}

impl World {
    fn new() -> Self {
        let mut w = World { walkers: Vec::new(), rng: 0x9E37_79B9_7F4A_7C15, tick: 0 };
        for _ in 0..MAX_CHAMPIONS {
            let walker = Walker { x: w.coord(), y: w.coord(), tx: w.coord(), ty: w.coord() };
            w.walkers.push(walker);
        }
        w
    }

    fn coord(&mut self) -> i64 {
        // xorshift64
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % WORLD_SIZE as u64) as i64
    }

    fn step(&mut self) {
        self.tick += 1;
        for i in 0..self.walkers.len() {
            let w = &mut self.walkers[i];
            w.x += (w.tx - w.x).clamp(-STEP, STEP);
            w.y += (w.ty - w.y).clamp(-STEP, STEP);
            if w.x == w.tx && w.y == w.ty {
                let (tx, ty) = (self.coord(), self.coord());
                self.walkers[i].tx = tx;
                self.walkers[i].ty = ty;
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        let champions = self
            .walkers
            .iter()
            .enumerate()
            .map(|(i, w)| Champion {
                id: i as u32 + 1,
                owner: i as u32,
                x_raw: w.x,
                y_raw: w.y,
                target: Some(Point { x_raw: w.tx, y_raw: w.ty }),
            })
            .collect();
        Snapshot { tick: self.tick, champions }
    }
}

pub struct Server {
    socket: UdpSocket,
    local_addr: SocketAddr,
    rx: Vec<u8>,
    rotation: Duration,
    secrets: Secrets,
    slots: Vec<Option<Slot>>,
    world: World,
    report: ServerReport,
}

enum Sender {
    Slot(usize),
    New,
}

impl Server {
    pub fn bind(config: ServerConfig) -> io::Result<Server> {
        let socket = Socket::new(Domain::for_address(config.bind), Type::DGRAM, Some(Protocol::UDP))?;
        // The OS may grant less (or more); the size obtained is reported.
        let _ = socket.set_recv_buffer_size(RECV_BUFFER_REQUEST);
        socket.bind(&config.bind.into())?;
        socket.set_nonblocking(true)?;
        let recv_buffer = socket.recv_buffer_size()?;
        let socket: UdpSocket = socket.into();
        let local_addr = socket.local_addr()?;
        Ok(Server {
            socket,
            local_addr,
            rx: vec![0; 65536],
            rotation: config.secret_rotation,
            secrets: Secrets { current: random_secret(), previous: random_secret(), since: None },
            slots: (0..MAX_SLOTS).map(|_| None).collect(),
            world: World::new(),
            report: ServerReport {
                inputs: 0,
                in_order: true,
                duplicates: 0,
                dropped_size: 0,
                dropped_decode: 0,
                dropped_protocol_id: 0,
                dropped_cookie: 0,
                dropped_caps: 0,
                challenge_replies: 0,
                welcomes_sent: 0,
                snapshots_sent: 0,
                pongs_sent: 0,
                disconnects_sent: 0,
                pending_slots: 0,
                confirmed_slots: 0,
                slots_created: 0,
                slots_confirmed: 0,
                slots_timed_out: 0,
                slots_disconnected: 0,
                datagrams_read: 0,
                recv_errors: 0,
                sends_refused_size: 0,
                sends_dropped: 0,
                ticks: 0,
                recv_buffer,
            },
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn report(&self) -> &ServerReport {
        &self.report
    }

    /// Drains the socket, applies what arrived, then sends this tick's datagrams.
    /// `now` is time since start on a monotonic clock.
    pub fn tick(&mut self, now: Duration) {
        self.report.ticks += 1;
        self.secrets.rotate(now, self.rotation);
        self.drain(now);
        self.expire(now);
        self.world.step();
        self.send_tick();
        self.count_slots();
    }

    /// Tells every slot at once that the server is going away, then frees them all.
    pub fn close(&mut self) {
        let goodbyes: Vec<_> = self
            .slots
            .iter()
            .flatten()
            .map(|s| {
                (s.addr, ServerDatagram { protocol_id: PROTOCOL_ID, cookie: s.cookie, disconnect: true, ..Default::default() })
            })
            .collect();
        for _ in 0..DISCONNECT_COPIES {
            for (addr, dg) in &goodbyes {
                self.send(dg, *addr);
            }
        }
        self.slots.iter_mut().for_each(|s| *s = None);
        self.count_slots();
    }

    fn drain(&mut self, now: Duration) {
        let mut buf = std::mem::take(&mut self.rx);
        let mut errors_in_a_row = 0;
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((n, from)) => {
                    errors_in_a_row = 0;
                    self.report.datagrams_read += 1;
                    self.handle(&buf[..n], from, now);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.report.recv_errors += 1;
                    errors_in_a_row += 1;
                    if errors_in_a_row >= MAX_RECV_ERRORS_IN_A_ROW {
                        break;
                    }
                }
            }
        }
        self.rx = buf;
    }

    fn expire(&mut self, now: Duration) {
        for slot in &mut self.slots {
            if slot.as_ref().is_some_and(|s| now.saturating_sub(s.last_rx) >= TIMEOUT) {
                *slot = None;
                self.report.slots_timed_out += 1;
            }
        }
    }

    /// Receive checks, in the order of TRANSPORT.md. A failed check drops and counts; no reply.
    fn handle(&mut self, data: &[u8], from: SocketAddr, now: Duration) {
        let report = &mut self.report;
        // 1. size
        if data.len() > MAX_DATAGRAM {
            report.dropped_size += 1;
            return;
        }
        // 2. decode
        let Ok(dg) = ClientDatagram::decode(data) else {
            report.dropped_decode += 1;
            return;
        };
        // 3. protocol id
        if dg.protocol_id != PROTOCOL_ID {
            report.dropped_protocol_id += 1;
            return;
        }
        // 4. address and cookie. A hello must be padded to the full size (amplification, A2).
        if dg.hello.is_some() && data.len() != MAX_DATAGRAM {
            report.dropped_cookie += 1;
            return;
        }
        let known = self.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.addr == from));
        let sender = match known {
            Some(i) => {
                if dg.cookie != self.slots[i].as_ref().map_or(0, |s| s.cookie) {
                    self.report.dropped_cookie += 1;
                    return;
                }
                Sender::Slot(i)
            }
            None => {
                if dg.hello.is_none() || self.slots.iter().all(Option::is_some) {
                    self.report.dropped_cookie += 1;
                    return;
                }
                if dg.cookie == 0 {
                    let reply = ServerDatagram {
                        protocol_id: PROTOCOL_ID,
                        cookie: cookie_for(&self.secrets.current, from, dg.client_nonce),
                        client_nonce: dg.client_nonce,
                        ..Default::default()
                    };
                    if self.send(&reply, from) {
                        self.report.challenge_replies += 1;
                    }
                    return;
                }
                let valid = [&self.secrets.current, &self.secrets.previous]
                    .iter()
                    .any(|s| cookie_for(s, from, dg.client_nonce) == dg.cookie);
                if !valid {
                    self.report.dropped_cookie += 1;
                    return;
                }
                Sender::New
            }
        };
        // 5. caps
        if !within_caps(&dg) {
            self.report.dropped_caps += 1;
            return;
        }
        // 6. accepted
        let i = match sender {
            Sender::Slot(i) => i,
            Sender::New => {
                let i = self.slots.iter().position(Option::is_none).expect("a free slot was checked");
                self.slots[i] = Some(Slot {
                    addr: from,
                    cookie: dg.cookie,
                    confirmed: false,
                    last_rx: now,
                    hello_seen: false,
                    last_applied: 0,
                    ping: None,
                });
                self.report.slots_created += 1;
                i
            }
        };
        let slot = self.slots[i].as_mut().expect("slot exists");
        slot.last_rx = now;
        if dg.disconnect {
            self.slots[i] = None;
            self.report.slots_disconnected += 1;
            return;
        }
        if !slot.confirmed {
            if dg.hello.is_some() {
                slot.hello_seen = true;
                return;
            }
            slot.confirmed = true;
            self.report.slots_confirmed += 1;
        }
        // A confirmed slot ignores `hello`.
        for input in &dg.inputs {
            if input.client_seq <= slot.last_applied {
                self.report.duplicates += 1;
            } else if input.client_seq == slot.last_applied.wrapping_add(1) {
                // Commands are counted, not used: they do not steer champions.
                self.report.in_order &= input.client_seq == slot.last_applied.wrapping_add(1);
                slot.last_applied = input.client_seq;
                self.report.inputs += 1;
            }
            // Any other input is past a gap: ignored, the client sends it again.
        }
        if let Some(ping) = &dg.ping {
            slot.ping = Some(ping.sent_at);
        }
    }

    fn send_tick(&mut self) {
        let snapshot = self.world.snapshot();
        let mut out = Vec::new();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let Some(slot) = slot else { continue };
            let mut dg = ServerDatagram { protocol_id: PROTOCOL_ID, cookie: slot.cookie, ..Default::default() };
            if slot.confirmed {
                dg.input_ack = slot.last_applied;
                dg.snapshot = Some(snapshot.clone());
                dg.pong = slot.ping.take().map(|sent_at| Pong { sent_at });
            } else if std::mem::take(&mut slot.hello_seen) {
                dg.welcome = Some(Welcome { player_id: i as u32, tick_rate: TICK_RATE });
                dg.padding = vec![0; padding_len(dg.encoded_len())];
            } else {
                continue;
            }
            out.push((slot.addr, dg));
        }
        for (addr, dg) in &out {
            self.send(dg, *addr);
        }
    }

    /// Encodes and sends one datagram, counting it by content. Returns whether it left.
    fn send(&mut self, dg: &ServerDatagram, to: SocketAddr) -> bool {
        let bytes = dg.encode_to_vec();
        if bytes.len() > MAX_DATAGRAM {
            self.report.sends_refused_size += 1;
            return false;
        }
        if self.socket.send_to(&bytes, to).is_err() {
            self.report.sends_dropped += 1;
            return false;
        }
        let r = &mut self.report;
        r.welcomes_sent += dg.welcome.is_some() as u64;
        r.snapshots_sent += dg.snapshot.is_some() as u64;
        r.pongs_sent += dg.pong.is_some() as u64;
        r.disconnects_sent += dg.disconnect as u64;
        true
    }

    fn count_slots(&mut self) {
        let slots = self.slots.iter().flatten();
        self.report.confirmed_slots = slots.clone().filter(|s| s.confirmed).count();
        self.report.pending_slots = slots.filter(|s| !s.confirmed).count();
    }
}

fn within_caps(dg: &ClientDatagram) -> bool {
    dg.hello.as_ref().map_or(true, |h| {
        h.player_name.len() <= MAX_NAME_BYTES && h.protocol_version == PROTOCOL_VERSION
    }) && dg.inputs.len() <= MAX_INPUTS_PER_DATAGRAM
        && dg.inputs.iter().all(|i| i.client_seq >= 1 && i.commands.len() <= MAX_COMMANDS_PER_INPUT)
}
