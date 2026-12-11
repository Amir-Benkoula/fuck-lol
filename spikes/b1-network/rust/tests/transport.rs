//! Client and loss tests. Integration test files cannot import each other, so the helpers here
//! follow the pattern of `tests/server.rs`.
//!
//! Two kinds of test:
//! - Unit-style tests: a raw socket (`Stub`) stands in for the server, and time moves through the
//!   `now` passed to `tick`; nothing sleeps for a protocol duration. macOS delivers loopback
//!   datagrams asynchronously, so `Rig::deliver` ticks the client at the same `now` until its
//!   report shows the datagram was read (bounded to 2 s). Each tick still sends a datagram and,
//!   once connected, creates an input, so assertions hold under extra ticks.
//! - Real-time tests (`Net`): the real server, the relay in its own thread and the client, ticked
//!   at 30 Hz from one `Instant`, with the relay's default delay, jitter and loss.
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use net_spike::*;
use prost::Message;

const TICK: Duration = Duration::from_nanos(1_000_000_000 / TICK_RATE as u64);

// ---- a raw socket in place of the server ----

struct Stub {
    sock: UdpSocket,
    peer: Option<SocketAddr>,
    cookie: u64,
    received: u64,
    max_len: usize,
    max_inputs: usize,
}

impl Stub {
    fn new() -> Stub {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        Stub { sock, peer: None, cookie: 0, received: 0, max_len: 0, max_inputs: 0 }
    }

    fn recv(&mut self) -> ClientDatagram {
        let mut buf = [0u8; 65536];
        let (n, from) = self.sock.recv_from(&mut buf).expect("no client datagram within 2 s");
        let dg = ClientDatagram::decode(&buf[..n]).expect("client datagram decodes");
        self.peer = Some(from);
        self.received += 1;
        self.max_len = self.max_len.max(n);
        self.max_inputs = self.max_inputs.max(dg.inputs.len());
        if dg.hello.is_some() {
            assert_eq!(n, MAX_DATAGRAM, "a hello is padded to exactly 1,200 B");
            assert!(dg.inputs.is_empty(), "a hello carries no inputs");
        }
        dg
    }

    fn recv_until(&mut self, stop: impl Fn(&ClientDatagram) -> bool) -> ClientDatagram {
        loop {
            let dg = self.recv();
            if stop(&dg) {
                return dg;
            }
        }
    }

    fn send(&self, dg: &ServerDatagram) {
        self.sock.send_to(&dg.encode_to_vec(), self.peer.expect("the client has not written yet")).unwrap();
    }

    fn base(&self) -> ServerDatagram {
        ServerDatagram { protocol_id: PROTOCOL_ID, cookie: self.cookie, ..Default::default() }
    }
}

struct Rig {
    stub: Stub,
    client: Client,
    now: Duration,
    expected_reads: u64,
}

fn client_to(server: SocketAddr, inputs: u32) -> Client {
    Client::connect(ClientConfig { server, bind: ([127, 0, 0, 1], 0).into(), inputs, ..Default::default() }).unwrap()
}

impl Rig {
    /// `inputs` stays small in tests that settle many times, so no window overflow can interfere.
    fn new(inputs: u32) -> Rig {
        let stub = Stub::new();
        let client = client_to(stub.sock.local_addr().unwrap(), inputs);
        Rig { stub, client, now: Duration::ZERO, expected_reads: 0 }
    }

    fn tick(&mut self) {
        self.client.tick(self.now);
    }

    fn deliver(&mut self, dg: ServerDatagram) {
        self.stub.send(&dg);
        self.expected_reads += 1;
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.client.report().datagrams_read < self.expected_reads {
            assert!(Instant::now() < deadline, "client did not read the datagram within 2 s");
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// First tick, then a challenge reply for the nonce of the client's `hello` (skipping the
    /// hellos of `ignore_nonce`, an earlier session on the same address). Returns the nonce.
    fn challenge(&mut self, cookie: u64, ignore_nonce: u64) -> u64 {
        self.tick();
        let hello = self.stub.recv_until(|d| d.hello.is_some() && d.cookie == 0 && d.client_nonce != ignore_nonce);
        self.stub.cookie = cookie;
        let reply = ServerDatagram { client_nonce: hello.client_nonce, ..self.stub.base() };
        self.deliver(reply);
        hello.client_nonce
    }

    /// After the challenge: the client sends hello with the cookie, then the stub welcomes it.
    fn welcome(&mut self) {
        self.tick();
        let cookie = self.stub.cookie;
        self.stub.recv_until(|d| d.hello.is_some() && d.cookie == cookie);
        self.deliver(ServerDatagram { welcome: Some(Welcome { player_id: 3, tick_rate: TICK_RATE }), ..self.stub.base() });
        assert_eq!(self.client.state(), ClientState::Connected);
    }

    fn handshake(&mut self) {
        self.challenge(0x1234_5678_9ABC, 0);
        self.welcome();
    }

    fn snapshot(&mut self, tick: u64) {
        let dg = ServerDatagram { snapshot: Some(snap(tick, 10)), ..self.stub.base() };
        self.deliver(dg);
    }
}

fn snap(tick: u64, champions: usize) -> Snapshot {
    Snapshot {
        tick,
        champions: (0..champions)
            .map(|i| Champion { id: i as u32 + 1, owner: i as u32, x_raw: 1, y_raw: 2, target: None })
            .collect(),
    }
}

// ---- unit-style tests, raw socket as the server ----

#[test]
fn connect_without_server_times_out() {
    // A port that was bound and then closed: nobody answers.
    let dead = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let mut client = client_to(dead, 300);
    for k in 0..=49u32 {
        client.tick(Duration::from_millis(100 * k as u64));
        assert_eq!(client.state(), ClientState::Connecting, "still connecting at {} ms", 100 * k);
    }
    client.tick(Duration::from_secs(5));
    assert_eq!(client.state(), ClientState::Disconnected(DisconnectReason::Timeout));
    assert_eq!(client.report().disconnects_sent, 0, "no cookie was adopted, so nothing is sent");
    let ticks = client.report().ticks;
    client.tick(Duration::from_secs(6));
    assert_eq!(client.report().ticks, ticks, "a disconnected client does nothing");
}

#[test]
fn snapshot_before_welcome_is_ignored() {
    let mut rig = Rig::new(3);
    rig.challenge(0x1234, 0);
    rig.tick();
    // Snapshot, ack and pong arrive before any welcome: none is used.
    let early = ServerDatagram {
        input_ack: 5,
        snapshot: Some(snap(7, 10)),
        pong: Some(Pong { sent_at: 0 }),
        ..rig.stub.base()
    };
    rig.deliver(early);
    let r = rig.client.report();
    assert_eq!(rig.client.state(), ClientState::Connecting);
    assert_eq!((r.snapshots_applied, r.snapshots_received, r.last_applied_tick), (0, 0, 0));
    assert_eq!(r.snapshots_before_welcome, 1);
    assert_eq!((r.highest_input_ack, r.rtt_samples), (0, 0));
    // After welcome, the same kind of snapshot is applied.
    rig.welcome();
    rig.snapshot(7);
    assert_eq!(rig.client.report().snapshots_applied, 1);
    assert_eq!(rig.client.report().last_applied_tick, 7);
}

#[test]
fn client_ignores_old_session_datagrams() {
    let mut rig = Rig::new(3);
    let nonce1 = rig.challenge(0x1111, 0);
    rig.welcome();
    let addr = rig.client.local_addr();
    let Rig { stub, client, .. } = rig;
    drop(client);
    // Same address and port again: a new session with a new nonce.
    let client2 = Client::connect(ClientConfig { server: stub.sock.local_addr().unwrap(), bind: addr, inputs: 3, ..Default::default() }).unwrap();
    assert_eq!(client2.local_addr(), addr);
    let mut rig = Rig { stub, client: client2, now: Duration::ZERO, expected_reads: 0 };
    rig.tick();
    let hello = rig.stub.recv_until(|d| d.hello.is_some() && d.cookie == 0 && d.client_nonce != nonce1);
    assert_ne!(hello.client_nonce, nonce1);
    // A server datagram of the previous session, and a challenge reply with the old nonce.
    let old_cookie = rig.stub.cookie;
    let old_snapshot = ServerDatagram { snapshot: Some(snap(50, 10)), ..rig.stub.base() };
    rig.deliver(old_snapshot);
    let old_reply = ServerDatagram { client_nonce: nonce1, ..rig.stub.base() };
    rig.deliver(old_reply);
    let r = rig.client.report();
    assert_eq!(r.dropped_cookie, 2);
    assert_eq!((rig.client.state(), r.snapshots_applied, r.snapshots_before_welcome), (ClientState::Connecting, 0, 0));
    // Then it connects normally.
    rig.stub.cookie = 0x2222;
    let reply = ServerDatagram { client_nonce: hello.client_nonce, ..rig.stub.base() };
    rig.deliver(reply);
    rig.welcome();
    rig.snapshot(1);
    assert_eq!(rig.client.report().snapshots_applied, 1);
    // The old cookie still gets nothing through.
    rig.stub.cookie = old_cookie;
    let again = ServerDatagram { snapshot: Some(snap(60, 10)), ..rig.stub.base() };
    rig.deliver(again);
    assert_eq!(rig.client.report().dropped_cookie, 3);
    assert_eq!(rig.client.report().last_applied_tick, 1);
}

#[test]
fn input_window_overflow_disconnects() {
    let mut rig = Rig::new(300);
    rig.handshake();
    // The stub reads and never replies: no ack ever arrives.
    let mut ticks = 0;
    while !matches!(rig.client.state(), ClientState::Disconnected(_)) {
        rig.now += TICK;
        rig.tick();
        ticks += 1;
        assert!(ticks < 100, "the client never gave up");
    }
    let r = rig.client.report().clone();
    assert_eq!(rig.client.state(), ClientState::Disconnected(DisconnectReason::InputWindowOverflow));
    assert_eq!(r.sends_refused_size, 0);
    assert_eq!(r.inputs_sent, 38, "38 inputs fit; the 39th is not created");
    // Read every datagram the client sent.
    while rig.stub.received < r.datagrams_sent {
        rig.stub.recv();
    }
    assert!(rig.stub.max_len <= MAX_DATAGRAM);
    assert_eq!(rig.stub.max_inputs, MAX_INPUTS_PER_DATAGRAM);
    assert_eq!(r.disconnects_sent, 5);
}

#[test]
fn oversized_fields_are_dropped() {
    // A welcome with player_id 256, before any welcome was accepted.
    let mut rig = Rig::new(3);
    rig.challenge(0x1234, 0);
    rig.tick();
    rig.deliver(ServerDatagram { welcome: Some(Welcome { player_id: 256, tick_rate: TICK_RATE }), ..rig.stub.base() });
    assert_eq!(rig.client.report().dropped_caps, 1);
    assert_eq!(rig.client.state(), ClientState::Connecting);
    rig.welcome(); // the next valid datagram is processed

    // A champion with owner 256, then a valid snapshot.
    let mut bad = snap(1, 10);
    bad.champions[4].owner = 256;
    rig.deliver(ServerDatagram { snapshot: Some(bad), ..rig.stub.base() });
    assert_eq!((rig.client.report().dropped_caps, rig.client.report().snapshots_applied), (2, 0));
    rig.snapshot(2);
    assert_eq!(rig.client.report().snapshots_applied, 1);

    // 11 champions, then a valid snapshot.
    rig.deliver(ServerDatagram { snapshot: Some(snap(3, 11)), ..rig.stub.base() });
    assert_eq!((rig.client.report().dropped_caps, rig.client.report().snapshots_applied), (3, 1));
    rig.snapshot(4);
    assert_eq!((rig.client.report().snapshots_applied, rig.client.report().last_applied_tick), (2, 4));
}

#[test]
fn snapshot_not_newer_is_not_applied() {
    let mut rig = Rig::new(3);
    rig.handshake();
    for (tick, applied, stale, last) in [(5, 1, 0, 5), (3, 1, 1, 5), (5, 1, 2, 5), (6, 2, 2, 6)] {
        rig.snapshot(tick);
        let r = rig.client.report();
        assert_eq!((r.snapshots_applied, r.stale_dropped, r.last_applied_tick), (applied, stale, last), "after tick {tick}");
        assert_eq!(r.snapshots_received, applied + stale);
    }
}

fn real_pair(inputs: u32) -> (Server, Client) {
    let server = Server::bind(ServerConfig { bind: ([127, 0, 0, 1], 0).into(), ..Default::default() }).unwrap();
    let client = client_to(server.local_addr(), inputs);
    (server, client)
}

/// Ticks both at a growing `now` (not slept: only loopback delivery is waited for).
fn until(server: &mut Server, client: &mut Client, now: &mut Duration, done: impl Fn(&Server, &Client) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !done(server, client) {
        assert!(Instant::now() < deadline, "condition not reached within 2 s");
        *now += TICK;
        client.tick(*now);
        server.tick(*now);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn disconnect_is_immediate() {
    // Client closes: the real server frees the slot, and 5 datagrams with the cookie left.
    let (mut server, mut client) = real_pair(3);
    let mut now = Duration::ZERO;
    until(&mut server, &mut client, &mut now, |s, c| c.state() == ClientState::Connected && s.report().confirmed_slots == 1);
    client.close();
    assert_eq!(client.state(), ClientState::Disconnected(DisconnectReason::Closed));
    assert_eq!(client.report().disconnects_sent, 5);
    let before = client.report().datagrams_sent;
    client.tick(now + TICK);
    assert_eq!(client.report().datagrams_sent, before, "a closed client sends nothing");
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.report().slots_disconnected == 0 {
        assert!(Instant::now() < deadline, "the slot was not freed within 2 s");
        now += TICK;
        server.tick(now);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!((server.report().slots_disconnected, server.report().confirmed_slots), (1, 0));
    assert_eq!(server.report().slots_timed_out, 0);

    // Server closes: the client reports it in the tick that reads the datagram.
    let (mut server, mut client) = real_pair(3);
    let mut now = Duration::ZERO;
    until(&mut server, &mut client, &mut now, |s, c| c.state() == ClientState::Connected && s.report().confirmed_slots == 1);
    server.close();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !matches!(client.state(), ClientState::Disconnected(_)) {
        assert!(Instant::now() < deadline, "the client did not see the disconnect within 2 s");
        now += TICK;
        client.tick(now);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(client.state(), ClientState::Disconnected(DisconnectReason::ServerDisconnect));
    assert_eq!(client.report().disconnects_sent, 0, "a received disconnect is not answered");

    // A disconnect with a wrong cookie is ignored; with the right one it ends the session.
    let mut rig = Rig::new(3);
    rig.handshake();
    let right = rig.stub.cookie;
    rig.stub.cookie = right ^ 1;
    rig.deliver(ServerDatagram { disconnect: true, ..rig.stub.base() });
    assert_eq!(rig.client.state(), ClientState::Connected);
    assert_eq!(rig.client.report().dropped_cookie, 1);
    rig.stub.cookie = right;
    rig.deliver(ServerDatagram { disconnect: true, ..rig.stub.base() });
    assert_eq!(rig.client.state(), ClientState::Disconnected(DisconnectReason::ServerDisconnect));
}

// ---- real-time tests: server, relay and client at 30 Hz ----

struct Net {
    server: Server,
    client: Client,
    stop: Arc<AtomicBool>,
    relay: Option<JoinHandle<RelayReport>>,
    start: Instant,
    n: u32,
}

impl Net {
    fn new() -> Net {
        let server = Server::bind(ServerConfig { bind: ([127, 0, 0, 1], 0).into(), ..Default::default() }).unwrap();
        let mut relay = Relay::bind(RelayConfig::new(([127, 0, 0, 1], 0).into(), server.local_addr())).unwrap();
        let client = client_to(relay.local_addr(), 300);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let relay = Some(std::thread::spawn(move || relay.run(&flag)));
        Net { server, client, stop, relay, start: Instant::now(), n: 0 }
    }

    /// Waits for the next tick instant and returns `now`, the same for everything ticked.
    fn pace(&mut self) -> Duration {
        self.n += 1;
        if let Some(wait) = (self.start + TICK * self.n).checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        self.start.elapsed()
    }

    fn tick_both(&mut self) -> Duration {
        let now = self.pace();
        self.server.tick(now);
        self.client.tick(now);
        now
    }

    fn finish(mut self) -> RelayReport {
        self.stop.store(true, Ordering::SeqCst);
        self.relay.take().unwrap().join().unwrap()
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[test]
fn reliable_inputs_survive_loss() {
    let mut net = Net::new();
    for _ in 0..900 {
        net.tick_both();
        if net.client.report().highest_input_ack == 300 {
            break;
        }
    }
    let server = net.server.report().clone();
    let client = net.client.report().clone();
    assert_eq!(net.client.state(), ClientState::Connected);
    // Every input was applied exactly once (a duplicate is skipped, a gap is never applied).
    assert_eq!(server.inputs, 300);
    assert!(server.in_order);
    // The evidence that the client got the server's word for all of them.
    assert_eq!(client.inputs_sent, 300);
    assert_eq!(client.highest_input_ack, 300);
    // The network really lost datagrams, both ways, and the client had to repeat inputs.
    let relay = net.finish();
    assert!(relay.to_server_dropped > 0 && relay.to_client_dropped > 0, "{relay:?}");
    assert!(server.duplicates > 0, "inputs were repeated on the wire");
}

#[test]
fn stale_snapshots_are_ignored() {
    let mut net = Net::new();
    let mut last = 0;
    for _ in 0..200 {
        net.tick_both();
        let tick = net.client.report().last_applied_tick;
        assert!(tick >= last, "the applied tick went from {last} to {tick}");
        last = tick;
    }
    // Stop the server and let the snapshots in flight land (the relay holds up to 75 ms).
    for _ in 0..6 {
        let now = net.pace();
        net.client.tick(now);
        let tick = net.client.report().last_applied_tick;
        assert!(tick >= last);
        last = tick;
    }
    let sent = net.server.report().snapshots_sent;
    let r = net.client.report().clone();
    net.finish();
    assert!(r.stale_dropped >= 1, "the relay's jitter should reorder some snapshots: {r:?}");
    assert!(r.snapshots_applied * 5 >= sent * 4, "applied {} of {sent} sent", r.snapshots_applied);
    assert_eq!(r.snapshots_applied + r.stale_dropped, r.snapshots_received);
}

#[test]
fn silent_peer_times_out() {
    const MARGIN: Duration = Duration::from_millis(200);
    // 1. The client goes silent: the server frees its slot within about 5 s.
    let mut net = Net::new();
    for _ in 0..150 {
        net.tick_both();
        if net.client.state() == ClientState::Connected && net.server.report().confirmed_slots == 1 {
            break;
        }
    }
    assert_eq!(net.server.report().confirmed_slots, 1, "never connected");
    let mut silent_since = Duration::ZERO;
    for _ in 0..30 {
        silent_since = net.tick_both();
    }
    let freed = loop {
        let now = net.pace();
        net.server.tick(now);
        if net.server.report().slots_timed_out == 1 {
            break now;
        }
        assert!(now < silent_since + TIMEOUT + MARGIN, "the slot was not freed in time");
    };
    let gap = freed - silent_since;
    assert!(gap >= Duration::from_millis(4500), "freed after only {gap:?}");
    assert_eq!(net.server.report().confirmed_slots, 0);
    net.finish();

    // 2. The server goes silent: the client reports a disconnect within about 5 s.
    let mut net = Net::new();
    for _ in 0..150 {
        net.tick_both();
        if net.client.state() == ClientState::Connected && net.server.report().confirmed_slots == 1 {
            break;
        }
    }
    assert_eq!(net.client.state(), ClientState::Connected, "never connected");
    let mut silent_since = Duration::ZERO;
    for _ in 0..30 {
        silent_since = net.tick_both();
    }
    let seen = loop {
        let now = net.pace();
        net.client.tick(now);
        if let ClientState::Disconnected(reason) = net.client.state() {
            assert!(matches!(reason, DisconnectReason::Timeout | DisconnectReason::InputWindowOverflow), "{reason:?}");
            break now;
        }
        assert!(now < silent_since + TIMEOUT + MARGIN, "the client did not notice in time");
    };
    assert!(seen - silent_since <= TIMEOUT + MARGIN);
    net.finish();
}
