//! The client side of the transport. Rules: TRANSPORT.md, "Checks on receive" (client lines).
//! Nothing here waits, batches or throttles: one datagram per tick with every unacked input in it,
//! and the newest snapshot is applied at once.
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use prost::Message;

use crate::{
    command, padding_len, ClientDatagram, Command, Hello, Input, MoveTo, Ping, ServerDatagram,
    MAX_CHAMPIONS, MAX_DATAGRAM, MAX_INPUTS_PER_DATAGRAM, PROTOCOL_ID, PROTOCOL_VERSION, TIMEOUT,
};

/// After this many receive errors in a row, this tick stops draining.
const MAX_RECV_ERRORS_IN_A_ROW: u32 = 64;
const DISCONNECT_COPIES: usize = 5;
const PING_PERIOD: Duration = Duration::from_secs(1);

pub struct ClientConfig {
    pub server: SocketAddr,
    /// Where the client socket binds. Port 0 by default.
    pub bind: SocketAddr,
    /// How many inputs to create, one per tick once connected.
    pub inputs: u32,
    pub player_name: String,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            server: ([127, 0, 0, 1], 7777).into(),
            bind: ([0, 0, 0, 0], 0).into(),
            inputs: 300,
            player_name: "player".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    Timeout,
    InputWindowOverflow,
    ServerDisconnect,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientState {
    Connecting,
    Connected,
    Disconnected(DisconnectReason),
}

/// Everything the client counts. Drops are counted per reason.
#[derive(Clone, Debug, Default)]
pub struct ClientReport {
    /// Distinct inputs created (not their copies on the wire).
    pub inputs_sent: u64,
    /// Snapshots in accepted datagrams after `welcome`: `applied + stale_dropped`.
    pub snapshots_received: u64,
    pub snapshots_applied: u64,
    pub stale_dropped: u64,
    /// Snapshots that arrived before `welcome` and were ignored (C6).
    pub snapshots_before_welcome: u64,
    pub rtt_samples: u64,
    pub rtt_ms_sum: u64,
    pub highest_input_ack: u32,
    pub last_applied_tick: u64,
    pub dropped_size: u64,
    pub dropped_decode: u64,
    pub dropped_protocol_id: u64,
    pub dropped_cookie: u64,
    pub dropped_caps: u64,
    pub datagrams_read: u64,
    pub recv_errors: u64,
    pub datagrams_sent: u64,
    pub disconnects_sent: u64,
    pub sends_refused_size: u64,
    pub sends_dropped: u64,
    /// UDP payload bytes.
    pub bytes_sent: u64,
    pub bytes_received: u64,
    /// From the first `hello` to the first applied snapshot.
    pub connect_time: Option<Duration>,
    pub ticks: u64,
}

impl ClientReport {
    /// Mean of the `pong` samples, in whole milliseconds.
    pub fn rtt_ms_avg(&self) -> u64 {
        if self.rtt_samples == 0 {
            0
        } else {
            (self.rtt_ms_sum + self.rtt_samples / 2) / self.rtt_samples
        }
    }
}

pub struct Client {
    socket: UdpSocket,
    local_addr: SocketAddr,
    rx: Vec<u8>,
    config_inputs: u32,
    player_name: String,
    nonce: u64,
    cookie: u64,
    state: ClientState,
    started: Option<Duration>,
    last_rx: Duration,
    next_ping: Duration,
    next_seq: u32,
    unacked: Vec<Input>,
    report: ClientReport,
}

impl Client {
    /// Binds and connects a non-blocking socket. Nothing is sent until the first `tick`.
    pub fn connect(config: ClientConfig) -> io::Result<Client> {
        let socket = UdpSocket::bind(config.bind)?;
        socket.connect(config.server)?;
        socket.set_nonblocking(true)?;
        let local_addr = socket.local_addr()?;
        let mut nonce = 0u64;
        while nonce == 0 {
            let mut b = [0u8; 8];
            getrandom::fill(&mut b).expect("the OS random source failed");
            nonce = u64::from_le_bytes(b);
        }
        Ok(Client {
            socket,
            local_addr,
            rx: vec![0; 65536],
            config_inputs: config.inputs,
            player_name: config.player_name,
            nonce,
            cookie: 0,
            state: ClientState::Connecting,
            started: None,
            last_rx: Duration::ZERO,
            next_ping: Duration::ZERO,
            next_seq: 1,
            unacked: Vec::new(),
            report: ClientReport::default(),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn state(&self) -> ClientState {
        self.state
    }

    pub fn report(&self) -> &ClientReport {
        &self.report
    }

    /// Reads what arrived, checks the timeout, creates this tick's input, then sends one datagram.
    /// `now` is time since start on a monotonic clock.
    pub fn tick(&mut self, now: Duration) {
        if matches!(self.state, ClientState::Disconnected(_)) {
            return;
        }
        self.report.ticks += 1;
        if self.started.is_none() {
            self.started = Some(now);
            self.last_rx = now;
        }
        self.drain(now);
        if matches!(self.state, ClientState::Disconnected(_)) {
            return;
        }
        if now.saturating_sub(self.last_rx) >= TIMEOUT {
            self.state = ClientState::Disconnected(DisconnectReason::Timeout);
            return;
        }
        if self.state == ClientState::Connected && self.next_seq <= self.config_inputs {
            if self.unacked.len() >= MAX_INPUTS_PER_DATAGRAM {
                self.disconnect(DisconnectReason::InputWindowOverflow);
                return;
            }
            self.unacked.push(new_input(self.next_seq));
            self.next_seq += 1;
            self.report.inputs_sent += 1;
        }
        self.send_tick(now);
    }

    /// Tells the server at once, then ends the session. Sends nothing before a cookie is adopted.
    pub fn close(&mut self) {
        if !matches!(self.state, ClientState::Disconnected(_)) {
            self.disconnect(DisconnectReason::Closed);
        }
    }

    fn disconnect(&mut self, reason: DisconnectReason) {
        if self.cookie != 0 {
            let dg = ClientDatagram { protocol_id: PROTOCOL_ID, cookie: self.cookie, disconnect: true, ..Default::default() };
            for _ in 0..DISCONNECT_COPIES {
                if self.send(&dg) {
                    self.report.disconnects_sent += 1;
                }
            }
        }
        self.state = ClientState::Disconnected(reason);
    }

    fn drain(&mut self, now: Duration) {
        let mut buf = std::mem::take(&mut self.rx);
        let mut errors_in_a_row = 0;
        while !matches!(self.state, ClientState::Disconnected(_)) {
            match self.socket.recv(&mut buf) {
                Ok(n) => {
                    errors_in_a_row = 0;
                    self.report.datagrams_read += 1;
                    self.report.bytes_received += n as u64;
                    self.handle(&buf[..n], now);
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

    /// Receive checks, in the order of TRANSPORT.md. A failed check drops and counts; no reply.
    fn handle(&mut self, data: &[u8], now: Duration) {
        let r = &mut self.report;
        if data.len() > MAX_DATAGRAM {
            r.dropped_size += 1;
            return;
        }
        let Ok(dg) = ServerDatagram::decode(data) else {
            r.dropped_decode += 1;
            return;
        };
        if dg.protocol_id != PROTOCOL_ID {
            r.dropped_protocol_id += 1;
            return;
        }
        if self.cookie == 0 {
            // Only a challenge reply that echoes the current nonce is read.
            if dg.client_nonce != self.nonce || dg.cookie == 0 {
                r.dropped_cookie += 1;
                return;
            }
            self.cookie = dg.cookie;
            self.last_rx = now;
            return;
        }
        if dg.cookie != self.cookie {
            r.dropped_cookie += 1;
            return;
        }
        let caps_ok = dg.welcome.as_ref().map_or(true, |w| w.player_id <= 255)
            && dg.snapshot.as_ref().map_or(true, |s| {
                s.champions.len() <= MAX_CHAMPIONS && s.champions.iter().all(|c| c.owner <= 255)
            });
        if !caps_ok {
            r.dropped_caps += 1;
            return;
        }
        if dg.client_nonce != 0 {
            return; // a later challenge reply: ignored
        }
        self.last_rx = now;
        if dg.disconnect {
            self.state = ClientState::Disconnected(DisconnectReason::ServerDisconnect);
            return;
        }
        if self.state == ClientState::Connecting {
            if dg.welcome.is_some() {
                self.state = ClientState::Connected;
            } else {
                self.report.snapshots_before_welcome += dg.snapshot.is_some() as u64;
                return;
            }
        }
        let r = &mut self.report;
        if dg.input_ack > r.highest_input_ack {
            r.highest_input_ack = dg.input_ack;
            self.unacked.retain(|i| i.client_seq > dg.input_ack);
        }
        if let Some(s) = &dg.snapshot {
            r.snapshots_received += 1;
            if s.tick > r.last_applied_tick {
                r.last_applied_tick = s.tick;
                r.snapshots_applied += 1;
                if r.connect_time.is_none() {
                    r.connect_time = Some(now.saturating_sub(self.started.unwrap_or(now)));
                }
            } else {
                r.stale_dropped += 1;
            }
        }
        if let Some(p) = &dg.pong {
            r.rtt_samples += 1;
            r.rtt_ms_sum += (now.as_millis() as u64).saturating_sub(p.sent_at);
        }
    }

    fn send_tick(&mut self, now: Duration) {
        let mut dg = ClientDatagram { protocol_id: PROTOCOL_ID, cookie: self.cookie, ..Default::default() };
        if self.state == ClientState::Connecting {
            dg.client_nonce = self.nonce;
            dg.hello = Some(Hello { protocol_version: PROTOCOL_VERSION, player_name: self.player_name.clone() });
            // A hello carries no inputs, so it is far below the limit before padding.
            debug_assert!(dg.encoded_len() < MAX_DATAGRAM / 2);
            dg.padding = vec![0; padding_len(dg.encoded_len())];
        } else {
            dg.inputs = self.unacked.clone();
            dg.snapshot_ack = self.report.last_applied_tick;
            if now >= self.next_ping {
                dg.ping = Some(Ping { sent_at: now.as_millis() as u64 });
                self.next_ping = now + PING_PERIOD;
            }
        }
        self.send(&dg);
    }

    /// Encodes and sends one datagram. Returns whether it left.
    fn send(&mut self, dg: &ClientDatagram) -> bool {
        let bytes = dg.encode_to_vec();
        if bytes.len() > MAX_DATAGRAM {
            self.report.sends_refused_size += 1;
            return false;
        }
        if self.socket.send(&bytes).is_err() {
            self.report.sends_dropped += 1;
            return false;
        }
        self.report.datagrams_sent += 1;
        self.report.bytes_sent += bytes.len() as u64;
        true
    }
}

fn new_input(seq: u32) -> Input {
    // Large raw values keep the encoded size at its worst case.
    let big = (seq as i64) << 32 | 1;
    Input { client_seq: seq, commands: vec![Command { kind: Some(command::Kind::MoveTo(MoveTo { x_raw: big, y_raw: big })) }] }
}
