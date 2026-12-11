//! Serialization interop: fixtures written here are read by the C# tests, and the reverse.
//! The same messages are defined in csharp/NetSpike.Tests/CodecTests.cs: keep both in step.

use net_spike::*;
use prost::Message;
use std::path::PathBuf;

const PROTOCOL_ID: u32 = 0xC0FF_EE01;
const COOKIE: u64 = 0xFEDC_BA98_7654_3210;
const NONCE: u64 = 0x0123_4567_89AB_CDEF;

fn fixture_path(lang: &str, name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(lang).join(name)
}

// ---- Messages (one function per shape) ----

fn point(x: i64, y: i64) -> Point {
    Point { x_raw: x, y_raw: y }
}

fn move_to(x: i64, y: i64) -> Command {
    Command { kind: Some(command::Kind::MoveTo(MoveTo { x_raw: x, y_raw: y })) }
}

fn stop() -> Command {
    Command { kind: Some(command::Kind::Stop(Stop {})) }
}

fn hello() -> Hello {
    Hello { protocol_version: 1, player_name: "Zoë 勇者".into() }
}

fn welcome() -> Welcome {
    Welcome { player_id: 255, tick_rate: 30 }
}

fn input_empty() -> Input {
    Input { client_seq: 1, commands: vec![] }
}

fn input_commands() -> Input {
    Input {
        client_seq: u32::MAX,
        commands: vec![move_to(i64::MIN, i64::MAX), stop(), move_to(0, 0), move_to(-1, 1 << 32)],
    }
}

fn champion(i: i64, with_target: bool) -> Champion {
    let (x, y) = match i {
        0 => (i64::MIN, i64::MAX),
        9 => (0, 0),
        _ => ((i - 5) << 32, -(i << 32) + i),
    };
    Champion {
        id: 1000 + i as u32,
        owner: 28 * i as u32,
        x_raw: x,
        y_raw: y,
        target: with_target.then(|| point((i << 32) + 1, -i)),
    }
}

fn snapshot(tick: u64, champions: i64, with_target: bool) -> Snapshot {
    Snapshot { tick, champions: (0..champions).map(|i| champion(i, with_target)).collect() }
}

fn ping() -> Ping {
    Ping { sent_at: u64::MAX }
}

fn pong() -> Pong {
    Pong { sent_at: 1 }
}

/// Deterministic filler so both languages write the same padding.
fn filler(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

/// Padding length that makes a datagram of `len` bytes without padding exactly 1,200 B:
/// 1 tag byte and a 2-byte length come with the field.
fn pad_len(len: usize) -> usize {
    1200 - len - 3
}

fn client_full() -> ClientDatagram {
    ClientDatagram {
        protocol_id: PROTOCOL_ID,
        cookie: COOKIE,
        client_nonce: NONCE,
        hello: Some(hello()),
        inputs: vec![input_commands(), input_empty()],
        snapshot_ack: u64::MAX,
        ping: Some(ping()),
        disconnect: true,
        padding: filler(3),
    }
}

fn server_full() -> ServerDatagram {
    ServerDatagram {
        protocol_id: PROTOCOL_ID,
        cookie: COOKIE,
        welcome: Some(welcome()),
        input_ack: u32::MAX,
        snapshot: Some(snapshot(u64::MAX, 10, true)),
        pong: Some(pong()),
        disconnect: true,
        client_nonce: NONCE,
        padding: filler(3),
    }
}

fn challenge_reply() -> ServerDatagram {
    ServerDatagram { protocol_id: PROTOCOL_ID, cookie: COOKIE, client_nonce: NONCE, ..Default::default() }
}

fn client_hello_padded() -> ClientDatagram {
    let mut d = ClientDatagram {
        protocol_id: PROTOCOL_ID,
        client_nonce: NONCE,
        hello: Some(hello()),
        ..Default::default()
    };
    d.padding = filler(pad_len(d.encoded_len()));
    d
}

fn server_welcome_padded() -> ServerDatagram {
    let mut d = ServerDatagram {
        protocol_id: PROTOCOL_ID,
        cookie: COOKIE,
        welcome: Some(welcome()),
        ..Default::default()
    };
    d.padding = filler(pad_len(d.encoded_len()));
    d
}

// ---- Fixture table ----

#[derive(Debug, PartialEq)]
enum Fx {
    Hello(Hello),
    Welcome(Welcome),
    Input(Input),
    Snapshot(Snapshot),
    Ping(Ping),
    Pong(Pong),
    Client(ClientDatagram),
    Server(ServerDatagram),
}

impl Fx {
    fn encode(&self) -> Vec<u8> {
        match self {
            Fx::Hello(m) => m.encode_to_vec(),
            Fx::Welcome(m) => m.encode_to_vec(),
            Fx::Input(m) => m.encode_to_vec(),
            Fx::Snapshot(m) => m.encode_to_vec(),
            Fx::Ping(m) => m.encode_to_vec(),
            Fx::Pong(m) => m.encode_to_vec(),
            Fx::Client(m) => m.encode_to_vec(),
            Fx::Server(m) => m.encode_to_vec(),
        }
    }

    /// Decodes `bytes` as the same message type as `self`.
    fn decode_like(&self, bytes: &[u8]) -> Result<Fx, prost::DecodeError> {
        Ok(match self {
            Fx::Hello(_) => Fx::Hello(Hello::decode(bytes)?),
            Fx::Welcome(_) => Fx::Welcome(Welcome::decode(bytes)?),
            Fx::Input(_) => Fx::Input(Input::decode(bytes)?),
            Fx::Snapshot(_) => Fx::Snapshot(Snapshot::decode(bytes)?),
            Fx::Ping(_) => Fx::Ping(Ping::decode(bytes)?),
            Fx::Pong(_) => Fx::Pong(Pong::decode(bytes)?),
            Fx::Client(_) => Fx::Client(ClientDatagram::decode(bytes)?),
            Fx::Server(_) => Fx::Server(ServerDatagram::decode(bytes)?),
        })
    }
}

fn fixtures() -> Vec<(&'static str, Fx)> {
    vec![
        ("hello.bin", Fx::Hello(hello())),
        ("welcome.bin", Fx::Welcome(welcome())),
        ("input_empty.bin", Fx::Input(input_empty())),
        ("input_commands.bin", Fx::Input(input_commands())),
        ("snapshot_targets.bin", Fx::Snapshot(snapshot(u64::MAX, 10, true))),
        ("snapshot_plain.bin", Fx::Snapshot(snapshot(1, 10, false))),
        ("snapshot_empty.bin", Fx::Snapshot(snapshot(1, 0, false))),
        ("ping.bin", Fx::Ping(ping())),
        ("pong.bin", Fx::Pong(pong())),
        ("client_full.bin", Fx::Client(client_full())),
        ("server_full.bin", Fx::Server(server_full())),
        ("challenge_reply.bin", Fx::Server(challenge_reply())),
        ("client_hello_padded.bin", Fx::Client(client_hello_padded())),
        ("server_welcome_padded.bin", Fx::Server(server_welcome_padded())),
    ]
}

// ---- Tests ----

#[test]
fn writes_fixtures() {
    for (name, fx) in fixtures() {
        std::fs::write(fixture_path("rust", name), fx.encode()).unwrap();
    }
}

#[test]
fn decodes_csharp_fixtures() {
    for (name, expected) in fixtures() {
        let bytes = std::fs::read(fixture_path("csharp", name)).unwrap();
        let decoded = expected.decode_like(&bytes).unwrap();
        assert_eq!(decoded, expected, "{name}: values differ");
        // Step 4: identical bytes are noted, not required; they hold for this schema.
        assert_eq!(bytes, expected.encode(), "{name}: C# and Rust bytes differ");
        assert_eq!(decoded.encode(), bytes, "{name}: re-encoding changed the bytes");
    }
    assert_eq!(challenge_reply().encode_to_vec().len(), 23);
    assert_eq!(client_hello_padded().encode_to_vec().len(), 1200);
    assert_eq!(server_welcome_padded().encode_to_vec().len(), 1200);
}

/// Small seeded generator (xorshift64): no dependency, same strings on every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn decode_rejects_truncated_and_garbage() {
    // Every strict prefix fails, or decodes to something else than the full message.
    for (name, fx) in fixtures() {
        let bytes = fx.encode();
        for len in 0..bytes.len() {
            if let Ok(prefix) = fx.decode_like(&bytes[..len]) {
                assert_ne!(prefix, fx, "{name}: prefix of {len} bytes decoded to the full message");
            }
        }
    }

    // Random strings: no panic; count the ones that decode.
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut client_ok, mut server_ok) = (0, 0);
    for _ in 0..1000 {
        let len = (rng.next() % 1201) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        client_ok += ClientDatagram::decode(&bytes[..]).is_ok() as u32;
        server_ok += ServerDatagram::decode(&bytes[..]).is_ok() as u32;
    }
    eprintln!("random strings decoded without error: {client_ok} as ClientDatagram, {server_ok} as ServerDatagram, of 1000");

    // Deeply nested unknown fields: 100,000 start-group tags (field 20), then as many end tags.
    let mut nested = vec![0x0D, 1, 0, 0, 0]; // a valid protocol_id first
    nested.extend((0..100_000).flat_map(|_| [0xA3, 0x01]));
    nested.extend((0..100_000).flat_map(|_| [0xA4, 0x01]));
    let _ = ClientDatagram::decode(&nested[..]);
    let _ = ServerDatagram::decode(&nested[..]);
    nested.truncate(5 + 2 * 50_000); // never closed
    let _ = ClientDatagram::decode(&nested[..]);
    let _ = ServerDatagram::decode(&nested[..]);
}

fn largest_champion(i: i64) -> Champion {
    Champion {
        id: u32::MAX,
        owner: 255,
        x_raw: i64::MIN + i,
        y_raw: i64::MAX - i,
        target: Some(point(i64::MIN, i64::MAX)),
    }
}

/// Typical values from TRANSPORT.md "Bytes per field": id and owner under 128, coordinates non-zero.
fn typical_champion(i: i64, with_target: bool) -> Champion {
    Champion {
        id: 1 + i as u32,
        owner: 1 + i as u32,
        x_raw: (i + 1) << 32,
        y_raw: -((i + 1) << 32),
        target: with_target.then(|| point((i + 1) << 33, (i + 1) << 34)),
    }
}

fn typical_snapshot(with_target: bool) -> Snapshot {
    // tick below 2^21
    Snapshot { tick: 1 << 20, champions: (0..10).map(|i| typical_champion(i, with_target)).collect() }
}

fn typical_server(with_target: bool) -> ServerDatagram {
    ServerDatagram {
        protocol_id: PROTOCOL_ID,
        cookie: COOKIE,
        input_ack: 1000,
        snapshot: Some(typical_snapshot(with_target)),
        ..Default::default()
    }
}

fn typical_input(seq: u32) -> Input {
    Input { client_seq: 1000 + seq, commands: vec![move_to(1 << 32, -(1 << 33))] }
}

#[test]
fn snapshot_fits_one_datagram() {
    let largest_snapshot = Snapshot { tick: u64::MAX, champions: (0..10).map(largest_champion).collect() };
    let largest_server = ServerDatagram {
        protocol_id: u32::MAX,
        cookie: u64::MAX,
        welcome: None, // pending slots get no snapshot
        input_ack: u32::MAX,
        snapshot: Some(largest_snapshot.clone()),
        pong: Some(Pong { sent_at: u64::MAX }),
        disconnect: true,
        client_nonce: 0, // challenge reply only
        padding: vec![],
    };
    // Largest client during play: 38 inputs of one maximal command, the cap of 38 per datagram.
    let largest_client = ClientDatagram {
        protocol_id: u32::MAX,
        cookie: u64::MAX,
        inputs: (0..38)
            .map(|_| Input { client_seq: u32::MAX, commands: vec![move_to(i64::MIN, i64::MAX)] })
            .collect(),
        snapshot_ack: u64::MAX,
        ping: Some(Ping { sent_at: u64::MAX }),
        disconnect: true,
        ..Default::default()
    };
    let typical_client = ClientDatagram {
        protocol_id: PROTOCOL_ID,
        cookie: COOKIE,
        inputs: (0..4).map(typical_input).collect(),
        snapshot_ack: 100_000,
        ..Default::default()
    };

    let largest = largest_server.encoded_len();
    assert!(largest <= 1200, "largest server datagram is {largest} bytes");
    assert!(largest_client.encoded_len() <= 1200);

    let rows = [
        ("snapshot, largest", largest_snapshot.encoded_len()),
        ("snapshot with targets, typical", typical_snapshot(true).encoded_len()),
        ("snapshot without targets, typical", typical_snapshot(false).encoded_len()),
        ("server during play, largest", largest),
        ("server during play with targets, typical", typical_server(true).encoded_len()),
        ("server during play without targets, typical", typical_server(false).encoded_len()),
        ("client during play, largest (38 inputs)", largest_client.encoded_len()),
        ("client during play, typical (4 inputs)", typical_client.encoded_len()),
        ("challenge reply", challenge_reply().encoded_len()),
    ];
    for (what, size) in rows {
        eprintln!("size: {what}: {size} B");
    }
}
