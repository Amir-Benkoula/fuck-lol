//! Server tests. Raw UDP sockets play the client; time is passed to `tick`, never slept.
//!
//! macOS delivers loopback datagrams asynchronously, so a datagram just sent may not be in the
//! server's queue yet. `Rig::settle` ticks at the same `now` until the report's count of datagrams
//! read catches up (bounded to 2 s). Repeated ticks at one `now` each send a snapshot to confirmed
//! slots, so tests assert per-tick properties, not totals. "Nothing was sent" is checked with the
//! report's send counters, never by waiting on a socket.
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use net_spike::*;
use prost::Message;

const PERIOD: Duration = Duration::from_secs(120);

struct Rig {
    server: Server,
    addr: SocketAddr,
    now: Duration,
    sent: u64,
}

impl Rig {
    fn new() -> Rig {
        let server = Server::bind(ServerConfig {
            bind: ([127, 0, 0, 1], 0).into(),
            secret_rotation: PERIOD,
        })
        .unwrap();
        let addr = server.local_addr();
        Rig { server, addr, now: Duration::ZERO, sent: 0 }
    }

    fn r(&self) -> &ServerReport {
        self.server.report()
    }

    fn tick(&mut self) {
        self.server.tick(self.now);
    }

    /// Sends without waiting; `settle` must follow.
    fn send(&mut self, from: &UdpSocket, bytes: &[u8]) {
        from.send_to(bytes, self.addr).unwrap();
        self.sent += 1;
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.r().datagrams_read < self.sent {
            assert!(Instant::now() < deadline, "server did not read every datagram within 2 s");
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(self.r().datagrams_read, self.sent);
    }

    fn deliver(&mut self, from: &UdpSocket, bytes: &[u8]) {
        self.send(from, bytes);
        self.settle();
    }
}

struct Client {
    sock: UdpSocket,
    nonce: u64,
    cookie: u64,
}

impl Client {
    fn new(nonce: u64) -> Client {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        Client { sock, nonce, cookie: 0 }
    }

    fn recv(&self) -> (usize, ServerDatagram) {
        let mut buf = [0u8; 65536];
        let n = self.sock.recv(&mut buf).expect("no datagram within 2 s");
        (n, ServerDatagram::decode(&buf[..n]).expect("server datagram decodes"))
    }

    /// Reads datagrams until `stop` accepts one; returns all read, in order.
    fn recv_until(&self, stop: impl Fn(&ServerDatagram) -> bool) -> Vec<ServerDatagram> {
        let mut all = Vec::new();
        loop {
            let (_, dg) = self.recv();
            let done = stop(&dg);
            all.push(dg);
            if done {
                return all;
            }
        }
    }

    fn hello(&self, cookie: u64) -> Vec<u8> {
        self.hello_named(cookie, "player")
    }

    fn hello_named(&self, cookie: u64, name: &str) -> Vec<u8> {
        padded(ClientDatagram {
            protocol_id: PROTOCOL_ID,
            cookie,
            client_nonce: self.nonce,
            hello: Some(Hello { protocol_version: PROTOCOL_VERSION, player_name: name.into() }),
            ..Default::default()
        })
    }

    fn plain(&self) -> ClientDatagram {
        ClientDatagram { protocol_id: PROTOCOL_ID, cookie: self.cookie, ..Default::default() }
    }

    /// Hello with cookie 0; the reply is 23 bytes and gives the cookie.
    fn challenge(&mut self, rig: &mut Rig) {
        let hello = self.hello(0);
        rig.deliver(&self.sock, &hello);
        // A reused socket may still hold snapshots of an earlier session: skip to the reply.
        let nonce = self.nonce;
        let reply = self.recv_until(|d| d.client_nonce == nonce).pop().unwrap();
        assert_eq!(reply.encoded_len(), 23);
        assert_ne!(reply.cookie, 0);
        self.cookie = reply.cookie;
    }

    /// Challenge, then hello with the cookie: a pending slot that has received its welcome.
    fn pending(&mut self, rig: &mut Rig) {
        self.challenge(rig);
        let hello = self.hello(self.cookie);
        rig.deliver(&self.sock, &hello);
        let welcome = self.recv_until(|d| d.welcome.is_some()).pop().unwrap();
        assert_eq!(welcome.encoded_len(), MAX_DATAGRAM);
    }

    /// Pending, then the first datagram without hello: a confirmed slot.
    fn connect(&mut self, rig: &mut Rig) {
        self.pending(rig);
        let plain = self.plain().encode_to_vec();
        rig.deliver(&self.sock, &plain);
    }

    fn with_inputs(&self, seqs: &[u32]) -> Vec<u8> {
        ClientDatagram { inputs: seqs.iter().map(|s| input(*s, 1)).collect(), ..self.plain() }.encode_to_vec()
    }
}

fn padded(mut dg: ClientDatagram) -> Vec<u8> {
    dg.padding = vec![0; padding_len(dg.encoded_len())];
    let bytes = dg.encode_to_vec();
    assert_eq!(bytes.len(), MAX_DATAGRAM);
    bytes
}

/// A datagram of exactly `len` bytes with no hello (padding only).
fn sized(client: &Client, len: usize) -> Vec<u8> {
    let mut dg = client.plain();
    dg.padding = vec![0; len - dg.encoded_len() - 3];
    let bytes = dg.encode_to_vec();
    assert_eq!(bytes.len(), len);
    bytes
}

fn input(seq: u32, commands: usize) -> Input {
    let command = Command { kind: Some(command::Kind::MoveTo(MoveTo { x_raw: 1, y_raw: 2 })) };
    Input { client_seq: seq, commands: vec![command; commands] }
}

fn non_decreasing(values: impl Iterator<Item = u64>) -> bool {
    let v: Vec<u64> = values.collect();
    v.windows(2).all(|w| w[0] <= w[1])
}

// ---- handshake ----

#[test]
fn short_hello_is_ignored() {
    let mut rig = Rig::new();
    let c = Client::new(1);
    // A hello of 1,199 bytes, and a tiny one: both are dropped without a reply.
    let mut dg = ClientDatagram {
        protocol_id: PROTOCOL_ID,
        client_nonce: 1,
        hello: Some(Hello { protocol_version: PROTOCOL_VERSION, player_name: "p".into() }),
        ..Default::default()
    };
    let tiny = dg.encode_to_vec();
    dg.padding = vec![0; padding_len(dg.encoded_len()) - 1];
    let almost = dg.encode_to_vec();
    assert_eq!(almost.len(), MAX_DATAGRAM - 1);
    rig.deliver(&c.sock, &tiny);
    rig.deliver(&c.sock, &almost);
    let r = rig.r();
    assert_eq!(r.dropped_cookie, 2);
    assert_eq!(r.challenge_replies + r.welcomes_sent + r.snapshots_sent + r.pongs_sent, 0);
    assert_eq!(r.pending_slots + r.confirmed_slots, 0);
}

#[test]
fn spoofed_hello_allocates_nothing() {
    let mut rig = Rig::new();
    // 1,000 distinct sources, in batches to stay under the open-file limit.
    for batch in 0..10u64 {
        let clients: Vec<Client> = (0..100).map(|i| Client::new(batch * 100 + i + 1)).collect();
        for c in &clients {
            let hello = c.hello(0);
            rig.send(&c.sock, &hello);
        }
        rig.settle();
        for c in &clients {
            let (n, reply) = c.recv();
            assert_eq!(n, 23);
            assert_eq!(reply.client_nonce, c.nonce);
        }
    }
    let r = rig.r();
    assert_eq!(r.challenge_replies, 1000);
    assert_eq!(r.pending_slots + r.confirmed_slots, 0);
    assert_eq!(r.slots_created, 0);
    assert_eq!(r.welcomes_sent + r.snapshots_sent + r.pongs_sent, 0);
}

#[test]
fn challenge_reply_not_larger_than_request() {
    let mut rig = Rig::new();
    let c = Client::new(1);
    for i in 1..=3u64 {
        let request = c.hello(0);
        rig.deliver(&c.sock, &request);
        let (n, _) = c.recv();
        assert!(n <= request.len());
        assert_eq!(rig.r().challenge_replies, i);
    }
    // Without a confirmed slot there is no snapshot or pong, even on request.
    let ping = ClientDatagram { ping: Some(Ping { sent_at: 9 }), ..c.plain() }.encode_to_vec();
    rig.deliver(&c.sock, &ping);
    let r = rig.r();
    assert_eq!(r.dropped_cookie, 1);
    assert_eq!(r.challenge_replies, 3);
    assert_eq!(r.welcomes_sent + r.snapshots_sent + r.pongs_sent, 0);
}

#[test]
fn welcome_repeats_until_hello_stops() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.challenge(&mut rig);
    for i in 1..=5u64 {
        let hello = c.hello(c.cookie);
        rig.deliver(&c.sock, &hello);
        // One welcome datagram for this hello, and nothing else.
        let (n, dg) = c.recv();
        assert_eq!(n, MAX_DATAGRAM);
        assert_eq!(dg.welcome.unwrap().tick_rate, TICK_RATE);
        assert!(dg.snapshot.is_none() && dg.pong.is_none());
        assert_eq!(rig.r().welcomes_sent, i);
        assert_eq!(rig.r().snapshots_sent, 0);
    }
    // A tick with no hello: the pending slot sends nothing.
    rig.tick();
    assert_eq!(rig.r().welcomes_sent, 5);
    assert_eq!(rig.r().snapshots_sent, 0);
    // The first datagram without hello confirms the slot; welcome stops, snapshots start.
    let plain = c.plain().encode_to_vec();
    rig.deliver(&c.sock, &plain);
    assert_eq!(rig.r().confirmed_slots, 1);
    for _ in 0..3 {
        let before = rig.r().snapshots_sent;
        rig.tick();
        assert_eq!(rig.r().snapshots_sent, before + 1);
        assert_eq!(rig.r().welcomes_sent, 5);
    }
    let (_, dg) = c.recv();
    assert!(dg.welcome.is_none() && dg.snapshot.is_some());
}

#[test]
fn replayed_hello_starts_no_stream() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);
    let recorded = c.hello(c.cookie);
    let goodbye = ClientDatagram { disconnect: true, ..c.plain() }.encode_to_vec();
    rig.deliver(&c.sock, &goodbye);
    assert_eq!(rig.r().slots_disconnected, 1);
    assert_eq!(rig.r().confirmed_slots, 0);

    let (snaps, replies) = (rig.r().snapshots_sent, rig.r().welcomes_sent + rig.r().challenge_replies);
    for _ in 0..100 {
        rig.send(&c.sock, &recorded);
    }
    rig.settle();
    let r = rig.r();
    // At most one reply per copy, each a padded welcome of at most 1,200 bytes; no stream.
    assert!(r.welcomes_sent + r.challenge_replies - replies <= 100);
    assert_eq!(r.sends_refused_size, 0);
    assert_eq!(r.snapshots_sent, snaps);
    assert_eq!(r.pongs_sent, 0);
    assert_eq!((r.pending_slots, r.confirmed_slots), (1, 0));
}

#[test]
fn old_cookie_is_rejected() {
    let mut rig = Rig::new();
    let (mut a, mut b) = (Client::new(1), Client::new(2));
    a.challenge(&mut rig);
    b.challenge(&mut rig);

    // One period later the previous secret still opens a slot.
    rig.now = PERIOD;
    let hello = a.hello(a.cookie);
    rig.deliver(&a.sock, &hello);
    assert_eq!(rig.r().slots_created, 1);

    // Two periods after issue the cookie is dead.
    rig.now = PERIOD * 2;
    let hello = b.hello(b.cookie);
    rig.deliver(&b.sock, &hello);
    assert_eq!(rig.r().dropped_cookie, 1);
    assert_eq!(rig.r().slots_created, 1);

    // One jump of more than two periods kills it too.
    let mut rig = Rig::new();
    let mut c = Client::new(3);
    c.challenge(&mut rig);
    rig.now = PERIOD * 3 + Duration::from_secs(1);
    let hello = c.hello(c.cookie);
    rig.deliver(&c.sock, &hello);
    assert_eq!(rig.r().dropped_cookie, 1);
    assert_eq!(rig.r().slots_created, 0);
}

#[test]
fn server_full_ignores_extra_hello() {
    let mut rig = Rig::new();
    let mut clients: Vec<Client> = (1..=11).map(Client::new).collect();
    let extra = clients.pop().unwrap();
    for c in &mut clients {
        c.pending(&mut rig);
    }
    assert_eq!(rig.r().pending_slots, MAX_SLOTS);
    let replies = rig.r().challenge_replies;

    // The 11th gets no reply.
    let hello = extra.hello(0);
    rig.deliver(&extra.sock, &hello);
    assert_eq!(rig.r().dropped_cookie, 1);
    assert_eq!(rig.r().challenge_replies, replies);

    // A hello with cookie 0 from an address that has a slot is dropped and frees nothing.
    let hello = clients[0].hello(0);
    rig.deliver(&clients[0].sock, &hello);
    assert_eq!(rig.r().dropped_cookie, 2);
    assert_eq!(rig.r().challenge_replies, replies);
    assert_eq!(rig.r().pending_slots, MAX_SLOTS);
    assert_eq!(rig.r().slots_disconnected + rig.r().slots_timed_out, 0);
}

// ---- checks on receive ----

#[test]
fn wrong_protocol_id_is_dropped() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);
    let stranger = Client::new(2);
    let before = (rig.r().challenge_replies, rig.r().welcomes_sent);

    let mut hello = ClientDatagram { protocol_id: 0xDEAD_BEEF, client_nonce: 2, ..Default::default() };
    hello.hello = Some(Hello { protocol_version: PROTOCOL_VERSION, player_name: "x".into() });
    let hello = padded(hello);
    rig.deliver(&stranger.sock, &hello);
    let from_slot = ClientDatagram { protocol_id: 7, ..c.plain() }.encode_to_vec();
    rig.deliver(&c.sock, &from_slot);

    let r = rig.r();
    assert_eq!(r.dropped_protocol_id, 2);
    assert_eq!((r.challenge_replies, r.welcomes_sent), before);
    assert_eq!(r.confirmed_slots, 1);
}

#[test]
fn wrong_cookie_is_dropped() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);

    let wrong = ClientDatagram { cookie: c.cookie ^ 1, inputs: vec![input(1, 1)], ..c.plain() };
    rig.deliver(&c.sock, &wrong.encode_to_vec());
    let wrong_goodbye = ClientDatagram { cookie: c.cookie ^ 1, disconnect: true, ..c.plain() };
    rig.deliver(&c.sock, &wrong_goodbye.encode_to_vec());
    // Cookie 0 from the slot's address: dropped, and the slot stays (no kick by a spoofed hello).
    let hello = c.hello(0);
    rig.deliver(&c.sock, &hello);
    let r = rig.r();
    assert_eq!(r.dropped_cookie, 3);
    assert_eq!((r.inputs, r.slots_disconnected), (0, 0));
    assert_eq!(r.confirmed_slots, 1);

    // The right cookie works.
    let good = c.with_inputs(&[1]);
    rig.deliver(&c.sock, &good);
    assert_eq!(rig.r().inputs, 1);

    // A wrong cookie does not restart the 5 s timer.
    rig.now = Duration::from_secs(4);
    rig.deliver(&c.sock, &wrong.encode_to_vec());
    rig.now = Duration::from_secs(5);
    rig.tick();
    assert_eq!(rig.r().confirmed_slots, 0);
    assert_eq!(rig.r().slots_timed_out, 1);
}

#[test]
fn datagram_from_other_address_is_dropped() {
    let mut rig = Rig::new();
    let mut a = Client::new(1);
    a.connect(&mut rig);
    let b = Client::new(1); // same nonce, other port

    rig.deliver(&b.sock, &a.with_inputs(&[1]));
    let replay = a.hello(a.cookie);
    rig.deliver(&b.sock, &replay);

    let r = rig.r();
    assert_eq!(r.dropped_cookie, 2);
    assert_eq!(r.inputs, 0);
    assert_eq!(r.slots_created, 1);
    assert_eq!(r.confirmed_slots, 1);
}

#[test]
fn old_connection_datagram_is_dropped() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);
    let old = c.cookie;
    let goodbye = ClientDatagram { disconnect: true, ..c.plain() }.encode_to_vec();
    rig.deliver(&c.sock, &goodbye);
    assert_eq!(rig.r().confirmed_slots, 0);

    // Same socket, new attempt, new nonce: a new cookie.
    c.nonce = 2;
    c.connect(&mut rig);
    assert_ne!(c.cookie, old);
    assert_eq!(rig.r().confirmed_slots, 1);

    let stale = ClientDatagram { cookie: old, ..c.plain() };
    let stale = ClientDatagram { inputs: vec![input(1, 1)], ..stale }.encode_to_vec();
    rig.deliver(&c.sock, &stale);
    assert_eq!(rig.r().dropped_cookie, 1);
    assert_eq!(rig.r().inputs, 0);
}

#[test]
fn oversized_datagram_is_dropped() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);

    rig.deliver(&c.sock, &sized(&c, MAX_DATAGRAM + 1));
    rig.deliver(&c.sock, &sized(&c, 8000));
    assert_eq!(rig.r().dropped_size, 2);
    assert_eq!(rig.r().malformed_dropped(), 2);

    // The next valid datagram is processed.
    let next = c.with_inputs(&[1]);
    rig.deliver(&c.sock, &next);
    assert_eq!(rig.r().inputs, 1);
}

#[test]
fn oversized_fields_are_dropped() {
    let mut rig = Rig::new();
    let mut a = Client::new(1);
    a.challenge(&mut rig);

    // A 33-byte name is dropped and opens no slot; a 32-byte name opens one.
    let long = a.hello_named(a.cookie, &"n".repeat(33));
    rig.deliver(&a.sock, &long);
    assert_eq!((rig.r().dropped_caps, rig.r().slots_created), (1, 0));
    let limit = a.hello_named(a.cookie, &"n".repeat(32));
    rig.deliver(&a.sock, &limit);
    assert_eq!(rig.r().slots_created, 1);
    let confirm = a.plain().encode_to_vec();
    rig.deliver(&a.sock, &confirm);
    assert_eq!(rig.r().confirmed_slots, 1);

    // 5 commands in one input are dropped; 4 are applied.
    let five = ClientDatagram { inputs: vec![input(1, 5)], ..a.plain() }.encode_to_vec();
    rig.deliver(&a.sock, &five);
    assert_eq!((rig.r().dropped_caps, rig.r().inputs), (2, 0));
    let four = ClientDatagram { inputs: vec![input(1, 4)], ..a.plain() }.encode_to_vec();
    rig.deliver(&a.sock, &four);
    assert_eq!(rig.r().inputs, 1);

    // 39 inputs in one datagram are dropped; 38 are applied.
    rig.deliver(&a.sock, &a.with_inputs(&(2..=40).collect::<Vec<_>>()));
    assert_eq!((rig.r().dropped_caps, rig.r().inputs), (3, 1));
    rig.deliver(&a.sock, &a.with_inputs(&(2..=39).collect::<Vec<_>>()));
    assert_eq!(rig.r().inputs, 39);

    // client_seq 0 is dropped.
    rig.deliver(&a.sock, &a.with_inputs(&[0]));
    assert_eq!((rig.r().dropped_caps, rig.r().inputs), (4, 39));

    // Another protocol_version is ignored.
    let mut b = Client::new(2);
    b.challenge(&mut rig);
    let wrong = ClientDatagram {
        hello: Some(Hello { protocol_version: PROTOCOL_VERSION + 1, player_name: "b".into() }),
        client_nonce: 2,
        ..b.plain()
    };
    rig.deliver(&b.sock, &padded(wrong));
    assert_eq!((rig.r().dropped_caps, rig.r().slots_created), (5, 1));
}

#[test]
fn garbage_datagrams_are_dropped() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);
    let other = Client::new(2);

    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for i in 0..1000 {
        let len = (next() % (MAX_DATAGRAM as u64 + 1)) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        // Half from the confirmed client's own address.
        let from = if i % 2 == 0 { &c.sock } else { &other.sock };
        rig.send(from, &bytes);
    }
    rig.settle();
    assert_eq!(rig.r().malformed_dropped(), 1000);
    assert_eq!((rig.r().inputs, rig.r().confirmed_slots), (0, 1));

    // The confirmed client keeps getting snapshots.
    let before = rig.r().snapshots_sent;
    for _ in 0..3 {
        rig.tick();
    }
    assert_eq!(rig.r().snapshots_sent, before + 3);
    let last = rig.r().ticks;
    let got = c.recv_until(|d| d.snapshot.as_ref().is_some_and(|s| s.tick == last));
    assert_eq!(got.last().unwrap().snapshot.as_ref().unwrap().champions.len(), MAX_CHAMPIONS);
}

#[test]
fn receive_loop_drains_all_datagrams() {
    let mut rig = Rig::new();
    let c = Client::new(1);
    let noise = ClientDatagram { protocol_id: 1, ..Default::default() }.encode_to_vec();
    for _ in 0..500 {
        rig.send(&c.sock, &noise);
    }
    // Ticks that read something: a drain that read one datagram per tick would need 500.
    let (mut productive, deadline) = (0, Instant::now() + Duration::from_secs(2));
    while rig.r().datagrams_read < 500 {
        assert!(Instant::now() < deadline, "not all 500 datagrams were read within 2 s");
        let before = rig.r().datagrams_read;
        rig.tick();
        productive += (rig.r().datagrams_read > before) as u32;
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(productive < 250, "{productive} ticks were needed");
    assert_eq!(rig.r().dropped_protocol_id, 500);
    assert_eq!(rig.r().recv_errors, 0);
}

// ---- play ----

#[test]
fn input_gap_and_duplicates_are_ignored() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);

    // 1 and 2 apply, the second 2 is a duplicate, 4 is past a gap.
    rig.deliver(&c.sock, &c.with_inputs(&[1, 2, 2, 4]));
    assert_eq!((rig.r().inputs, rig.r().duplicates), (2, 1));
    // The client repeats from the oldest unacked input: 3 and 4 apply.
    rig.deliver(&c.sock, &c.with_inputs(&[3, 4]));
    assert_eq!((rig.r().inputs, rig.r().duplicates), (4, 1));
    // 5 applies, 7 is past a gap.
    rig.deliver(&c.sock, &c.with_inputs(&[5, 7]));
    assert_eq!((rig.r().inputs, rig.r().duplicates), (5, 1));
    // Old inputs count as duplicates only.
    rig.deliver(&c.sock, &c.with_inputs(&[1, 5]));
    assert_eq!((rig.r().inputs, rig.r().duplicates), (5, 3));
    assert!(rig.r().in_order);
}

#[test]
fn input_ack_is_cumulative() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);

    let mut seen = Vec::new();
    for (seqs, expected) in [(&[1, 2, 3][..], 3), (&[2], 3), (&[5], 3), (&[4, 5], 5), (&[1], 5)] {
        rig.deliver(&c.sock, &c.with_inputs(seqs));
        let last = rig.r().ticks;
        let got = c.recv_until(|d| d.snapshot.as_ref().is_some_and(|s| s.tick == last));
        assert_eq!(got.last().unwrap().input_ack, expected);
        seen.extend(got);
    }
    // The ack never moved down, over the whole stream.
    assert!(non_decreasing(seen.iter().map(|d| d.input_ack as u64)));
}

#[test]
fn replayed_datagram_is_applied_once() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);

    let dg = ClientDatagram {
        inputs: vec![input(1, 1)],
        snapshot_ack: 3,
        ping: Some(Ping { sent_at: 7 }),
        ..c.plain()
    }
    .encode_to_vec();
    for _ in 0..100 {
        rig.send(&c.sock, &dg);
    }
    rig.settle();
    assert_eq!((rig.r().inputs, rig.r().duplicates), (1, 99));
    let last = rig.r().ticks;
    let got = c.recv_until(|d| d.snapshot.as_ref().is_some_and(|s| s.tick == last));
    assert_eq!(got.last().unwrap().input_ack, 1);
    assert!(non_decreasing(got.iter().map(|d| d.input_ack as u64)));
    assert!(non_decreasing(got.iter().filter_map(|d| d.snapshot.as_ref()).map(|s| s.tick)));
}

#[test]
fn pong_is_rate_limited() {
    let mut rig = Rig::new();
    let mut c = Client::new(1);
    c.connect(&mut rig);

    let (ticks, pongs) = (rig.r().ticks, rig.r().pongs_sent);
    for i in 1..=100 {
        let ping = ClientDatagram { ping: Some(Ping { sent_at: i }), ..c.plain() };
        rig.send(&c.sock, &ping.encode_to_vec());
    }
    rig.settle();
    let sent = rig.r().pongs_sent - pongs;
    // At most one pong per tick, and the newest ping wins.
    assert!(sent >= 1 && sent <= rig.r().ticks - ticks && sent < 100);
    let last = rig.r().ticks;
    let got = c.recv_until(|d| d.snapshot.as_ref().is_some_and(|s| s.tick == last));
    let pongs_seen: Vec<u64> = got.iter().filter_map(|d| d.pong.as_ref()).map(|p| p.sent_at).collect();
    assert_eq!(pongs_seen.len() as u64, sent);
    assert!(non_decreasing(pongs_seen.iter().copied()));
    assert_eq!(*pongs_seen.last().unwrap(), 100);
    // A pong is never resent.
    let done = rig.r().pongs_sent;
    rig.tick();
    assert_eq!(rig.r().pongs_sent, done);

    // A pending slot gets none: its ping is not kept, and confirming later sends no pong.
    let mut p = Client::new(2);
    p.challenge(&mut rig);
    let hello = ClientDatagram {
        ping: Some(Ping { sent_at: 5 }),
        hello: Some(Hello { protocol_version: PROTOCOL_VERSION, player_name: "p".into() }),
        client_nonce: 2,
        ..p.plain()
    };
    rig.deliver(&p.sock, &padded(hello));
    let plain = p.plain().encode_to_vec();
    rig.deliver(&p.sock, &plain);
    rig.tick();
    assert_eq!(rig.r().pongs_sent, done);
}

// ---- end of session ----

#[test]
fn silent_peer_times_out() {
    let mut rig = Rig::new();
    let (mut c, mut p) = (Client::new(1), Client::new(2));
    c.connect(&mut rig);
    p.pending(&mut rig);

    // Just under 5 s: both alive.
    rig.now = Duration::from_millis(4999);
    rig.tick();
    assert_eq!((rig.r().confirmed_slots, rig.r().pending_slots, rig.r().slots_timed_out), (1, 1, 0));

    // Any accepted datagram restarts the timer.
    let plain = c.plain().encode_to_vec();
    rig.deliver(&c.sock, &plain);
    rig.now = Duration::from_secs(5);
    rig.tick();
    assert_eq!((rig.r().confirmed_slots, rig.r().pending_slots, rig.r().slots_timed_out), (1, 0, 1));

    rig.now = Duration::from_millis(9998);
    rig.tick();
    assert_eq!(rig.r().confirmed_slots, 1);
    rig.now = Duration::from_millis(9999);
    rig.tick();
    assert_eq!((rig.r().confirmed_slots, rig.r().slots_timed_out), (0, 2));

    // The freed slot does not come back on an old datagram.
    rig.deliver(&c.sock, &plain);
    assert_eq!(rig.r().dropped_cookie, 1);
    assert_eq!(rig.r().confirmed_slots, 0);
}

#[test]
fn disconnect_is_immediate() {
    let mut rig = Rig::new();
    let (mut c, mut other) = (Client::new(1), Client::new(9));
    c.connect(&mut rig);

    // A disconnect with a wrong cookie, or from another address, is ignored.
    let wrong = ClientDatagram { cookie: c.cookie ^ 1, disconnect: true, ..c.plain() }.encode_to_vec();
    rig.deliver(&c.sock, &wrong);
    let right = ClientDatagram { disconnect: true, ..c.plain() }.encode_to_vec();
    rig.deliver(&other.sock, &right);
    assert_eq!((rig.r().dropped_cookie, rig.r().confirmed_slots), (2, 1));

    // The real one frees the slot at once, and the stream stops.
    rig.deliver(&c.sock, &right);
    assert_eq!((rig.r().confirmed_slots, rig.r().slots_disconnected), (0, 1));
    let snaps = rig.r().snapshots_sent;
    rig.tick();
    rig.tick();
    assert_eq!(rig.r().snapshots_sent, snaps);

    // On close, every slot, pending or confirmed, gets 5 disconnects with its own cookie.
    c.connect(&mut rig);
    other.pending(&mut rig);
    let sent = rig.r().disconnects_sent;
    rig.server.close();
    assert_eq!(rig.r().disconnects_sent, sent + 10);
    assert_eq!((rig.r().pending_slots, rig.r().confirmed_slots), (0, 0));
    for client in [&c, &other] {
        let mut goodbyes = 0;
        while goodbyes < 5 {
            let (_, dg) = client.recv();
            if dg.disconnect {
                assert_eq!((dg.protocol_id, dg.cookie), (PROTOCOL_ID, client.cookie));
                goodbyes += 1;
            }
        }
    }
}
