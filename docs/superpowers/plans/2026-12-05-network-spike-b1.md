# Network Spike (B1) Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Choose, with evidence, the message serialization and the UDP transport used between the Rust game server and the C# (Unity) client, prove that both sides exchange messages over them, and record the decision (closes ADR-005).

**Architecture:** Throwaway prototypes in `spikes/b1-network/`, outside the `server/` workspace: a Rust package with a UDP server, a UDP client and a lossy UDP relay, and a .NET console client. Both sides use the same schema and the same wire protocol. Measurements, the comparison and the decision go to `spikes/b1-network/FINDINGS.md`.

**Tech Stack:** Rust stable (1.91), .NET SDK (console and xUnit test projects), `protoc` 29.3 (already installed), the candidate libraries listed below.

**Spec:** `docs/server-roadmap.md` (phase B1) and `README.md` ("Principles to follow" 4 and 7, "Stack").

## Global Constraints

- Time box: 2 working days, extended on 2026-12-09 when the custom transport layer was chosen. Task 1 estimated that layer at 4 to 8 person-days for both languages with tests. At the end of each task, record the state in `FINDINGS.md`. "No candidate meets the requirements, here is why" is a valid outcome.
- Nothing may slow packet delivery during play (Amir, 2026-12-09). Every transport choice states its latency cost: none, connection time only, or per packet. A choice with a per-packet cost is not taken; it goes to the open questions for Amir. Per-packet costs include:
  - waiting on an acknowledgement or a resend timer before a message can be used;
  - holding later messages behind a lost one;
  - delaying or batching sends;
  - throttling below the 30 Hz send rate.
- Spike code lives only in `spikes/b1-network/`. Nothing is added to `server/`, `client/` or `sim-core`.
- Hard requirement: the chosen serialization and transport must each have a maintained C# implementation usable in Unity (netstandard2.1, works under IL2CPP, no `System.Reflection.Emit` at runtime), even though the client is paused.
- Same wire format on both sides, proven at byte level by the spike. No "almost compatible" port.
- Messages are defined once in a neutral schema and generated for Rust and C# (README principles 4 and 7).
- Coordinates travel as raw Q32.32 integers (`i64`), never as floats.
- A 10-champion snapshot must fit in one UDP datagram of at most 1,200 bytes.
- Test network conditions: 100 ms round trip and 5 % loss, produced by the spike's own lossy relay.
- Libraries must have licenses compatible with a closed-source commercial game (MIT, BSD, Apache-2.0, zlib). No GPL.
- Encryption and connect tokens are out of scope for B1; `FINDINGS.md` notes each candidate's options.
- English for code, docs and commit messages. Branch: `feature/network-spike-b1`.

## Review Focus

1. A message encoded in Rust decodes in C# to the same values, and the reverse. Test in Task 2.
2. Inputs under 5 % loss and 100 ms round trip: every command arrives exactly once and in order. Test in Tasks 3, 3b and 4.
3. A snapshot older than the last one received is ignored. Test in Tasks 3b and 4.
4. A truncated or garbage datagram does not crash the Rust server; it is dropped and counted. Test in Tasks 2 and 3.
5. A silent peer is detected as disconnected within 5 seconds on both sides. Test in Tasks 3, 3b and 4.

---

## Candidates

Found on 2026-12-05. Every claim below is unverified until Task 1 checks it.

**Transport**

| Candidate | Rust side | C# side | Known risk |
|---|---|---|---|
| KCP | a Rust KCP crate, plus kcp2k's framing | kcp2k (MIT, Mirror's default transport, all platforms except WebGL) | kcp2k adds its own framing (channel byte, handshake) on top of KCP; the Rust side must reproduce it exactly |
| ENet | `rusty_enet` 0.4.0 (port of ENet 1.3.18) | a C# binding that speaks standard ENet | `rusty_enet` calls itself not ready for serious use; ENet-CSharp uses a modified protocol and may not talk to standard ENet |
| Custom layer | written for the spike | written for the spike | sequence numbers, acks and resend in two languages; we own every bug |

Excluded: LiteNetLib (no compatible Rust implementation), QUIC (no Unity support), renet (Rust-only channel layer).

**Serialization**

| Candidate | Rust side | C# side | Known risk |
|---|---|---|---|
| Protobuf | `prost` | Google.Protobuf | past IL2CPP issues with code stripping and reflection (workaround: preserve the assembly) |
| FlatBuffers | official generator | official generator | needs `flatc` (`brew install flatbuffers`) |

Prototype order: the best-ranked candidate of each list after Task 1. If it fails a hard requirement inside its task, switch once to the next one.

**Decision (Amir, 2026-12-09):**
- Serialization: Protobuf.
- Transport: our own custom UDP layer, written in Rust and in C#, with the packet envelope described in the same Protobuf schema as the messages. KCP (a vendored kcp2k plus our Rust framing) stays the documented fallback.
- Task 1b's checklist is `spikes/b1-network/TRANSPORT.md`. Tasks 2 to 4 below build and test what it lists. The section "Transport rules" sums it up.

## Spike messages

The schema is the sketch in `TRANSPORT.md`, section "Packet envelope". Each datagram is one `ClientDatagram` or one `ServerDatagram`, and these two carry the messages below. The messages mirror `sim-core` types without depending on the crate:

- `Hello { protocol_version: u32, player_name: string }`
- `Welcome { player_id: u8, tick_rate: u32 }`
- `Input { client_seq: u32, commands: [Command] }`, `Command = MoveTo { x_raw: i64, y_raw: i64 } | Stop`
- `Snapshot { tick: u64, champions: [Champion] }`, `Champion { id: u32, owner: u8, x_raw: i64, y_raw: i64, target: optional { x_raw: i64, y_raw: i64 } }`
- `Ping { sent_at: u64 }`, `Pong { sent_at: u64 }`

`u8` values travel as `uint32`. Rust converts them with `try_from`, and a value above 255 is a decode error. Coordinates travel as `sfixed64`.

There are no channels:
- every client datagram repeats the inputs the server has not acknowledged;
- snapshots, pings and pongs are never resent, and the newest snapshot wins;
- `Hello` is repeated until `Welcome` arrives.

## Transport rules

`TRANSPORT.md` gives each rule with its source, its latency cost and its test. This section is what Tasks 2 to 4 build. It also carries the corrections from the Task 1b review, so where the two differ, this section wins.

- **Size.** Every datagram is at most 1,200 bytes of UDP payload. A larger one is refused on send and dropped on receive, and both are counted. A datagram with `hello` or `welcome` is padded to exactly 1,200 bytes with the `padding` field.
- **Handshake.**
  1. The client draws a random `client_nonce` for each connection attempt. It sends `hello` with cookie 0 every tick.
  2. The server answers each `hello` with a 23-byte challenge reply (`protocol_id`, `cookie`, `client_nonce`) and stores nothing. The cookie is SipHash-2-4 of the client's IP, port and `client_nonce`, keyed with a random 128-bit secret. The secret rotates every 120 s, and the previous secret stays valid for one more period.
  3. The client adopts the cookie of the first challenge reply that echoes its current nonce. From then on, it sends `hello` with that cookie every tick.
  4. The server checks the caps and `protocol_version`, then recomputes the cookie with both secrets. On a match, it creates a pending slot if one of the 10 is free, and starts the slot's 5 s timer. A pending slot sends nothing but `welcome`: one datagram per tick in which a `hello` arrived.
  5. The client's first datagram without `hello` confirms the slot. Snapshots and pongs start at the next tick. A confirmed slot ignores `hello`.
- **Checks on receive,** in this order: size, decode, `protocol_id`, address and cookie, caps. A failed check drops and counts the datagram; it never panics and never replies. The caps:
  - `player_name` up to 32 bytes;
  - up to 4 commands per input, and up to 38 inputs per datagram;
  - `player_id` and `owner` up to 255;
  - up to 10 champions;
  - `client_seq` at least 1.
- **Each tick,** the client sends one datagram, and the server sends one datagram to each confirmed slot, even with nothing new.
  - The client's datagram carries all unacked inputs, oldest first, and `snapshot_ack` (the newest tick received). It adds a `ping` once per second. When the unacked inputs no longer fit in 1,200 bytes, the client disconnects (`TRANSPORT.md`, open question 1).
  - The server's datagram carries the newest snapshot and `input_ack` (the highest `client_seq` applied). It adds a `pong` for the newest `ping` received since the last tick.
- **Applying.** The server applies the run of inputs that starts at `last_applied + 1`, and ignores every other input. The client applies a snapshot only if its `tick` is newer than the last applied one. `input_ack` and `snapshot_ack` only move up.
- **Time.** The caller passes the time to both sides, as a `Duration` since start on a monotonic clock, so tests can move it. 5 s without an accepted datagram ends the session on either side, and also bounds connecting.
- **Disconnect.** On close, a side sends 5 datagrams with `disconnect = true` at once. The other side accepts them only from the slot's address with its cookie.
- **Sockets.** Sockets are non-blocking, and a send that would block is dropped and counted.
  - The server binds the address given by `--bind`. Each tick, it drains every waiting datagram with a 64 KiB buffer. It requests a 1 MiB receive buffer and logs the size it got.
  - The client binds port 0 and connects its socket to the server's address.

## File Structure

| Path | Responsibility |
|---|---|
| `spikes/b1-network/README.md` | How to install and run the prototypes |
| `spikes/b1-network/FINDINGS.md` | Comparison table, measurements, decision |
| `spikes/b1-network/TRANSPORT.md` | The transport checklist learned from KCP (Task 1b) |
| `spikes/b1-network/.gitignore` | `rust/target/`, `csharp/**/bin/`, `csharp/**/obj/` |
| `spikes/b1-network/schema/` | The message schema |
| `spikes/b1-network/fixtures/` | Binary message fixtures shared by both languages |
| `spikes/b1-network/rust/` | Cargo package `net-spike` (own `Cargo.toml`, not in the `server/` workspace): `src/lib.rs` (generated types and the transport: `Server`, `Client`, `Relay`; modules under `src/` as needed), `src/bin/server.rs`, `src/bin/client.rs`, `src/bin/relay.rs` (thin wrappers around the library), `tests/` |
| `spikes/b1-network/csharp/` | `NetSpike` console app (generated types and the client side of the transport) and `NetSpike.Tests` xUnit project |

---

### Task 0: Prerequisites

- [ ] The team installs the .NET SDK: `brew install --cask dotnet-sdk`, then `dotnet --version` prints a version.
- [ ] Create `feature/network-spike-b1` from an up-to-date `main` and commit this plan.

### Task 1: Research and shortlist (no code)

**Files:** Create `spikes/b1-network/FINDINGS.md`.

- [ ] **Step 1:** For every candidate above, fill one row with: latest release and date, signs of maintenance (recent commits, open issues answered), license, Unity status (netstandard2.1, IL2CPP, mobile), wire-compatibility evidence between the Rust and C# implementations, reliable and unreliable channels, fragmentation and MTU handling, encryption options. Each claim carries a source link.
- [ ] **Step 2:** Rank the candidates against the Global Constraints and write the prototype order with one sentence of reasoning each. A candidate that fails a hard requirement is marked excluded, with the reason.
- [ ] **Step 3:** Commit: `Add network spike findings: candidates and shortlist`

### Task 1b: Custom transport checklist learned from KCP (no code)

KCP has met most reliability problems in many shipped games. This task turns its experience into the checklist our layer is built and tested against. The design is already set:
- every datagram from the client repeats the inputs the server has not acknowledged yet;
- snapshots, pings and pongs are never resent, and the newest snapshot wins;
- `Hello` is repeated until `Welcome` arrives;
- the server applies inputs in `client_seq` order and drops duplicates.

**Files:** Create `spikes/b1-network/TRANSPORT.md`.

- [ ] **Step 1:** List every mechanism of two sources, each with the risk it covers and a source link to the file and line, at a pinned commit:
  - the KCP core: upstream `ikcp.c`, and kcp2k's `Kcp.cs` port at commit 66efda6;
  - kcp2k's connection layer: handshake, cookie, channels, ping, timeout, dead link, disconnect, queue limits, input validation.
- [ ] **Step 2:** For each mechanism, record:
  - our choice: copy it, do it differently, or not needed, with the reason;
  - its latency cost: none, connection time only, or per packet;
  - the test that will prove it in Tasks 3 and 4.
- [ ] **Step 3:** List the risks that KCP and kcp2k do not cover, from three sources:
  - kcp2k's open issues and pull requests, as known gaps;
  - what ENet covers that KCP does not;
  - the attacks a public UDP game server meets: spoofed source addresses, amplification, connection floods, replayed packets, oversized or malformed datagrams.

  For each risk, give our choice, or mark it deferred with the reason. Encryption and real connect tokens are out of B1.
- [ ] **Step 4:** Define the packet envelope: every field each datagram carries, its type in the Protobuf schema, and the bytes it adds. Examples of fields: protocol id, connection cookie, packet sequence, ack and ack bitfield, messages. Check that a 10-champion snapshot plus the envelope fits in 1,200 bytes.
- [ ] **Step 5:** List the open questions for Amir: choices with a latency cost, and anything the sources do not settle.
- [ ] **Step 6:** Commit: `Add the custom transport checklist learned from KCP`

### Task 2: Serialization interop

**Files:** `schema/`, `fixtures/`, `.gitignore`, `rust/Cargo.toml`, `rust/src/lib.rs`, `rust/tests/codec.rs`, `csharp/NetSpike/NetSpike.csproj`, `csharp/NetSpike.Tests/` (project file and `CodecTests.cs`)

- [ ] **Step 1:** Write the schema from the sketch in `TRANSPORT.md`, including `client_nonce = 8` in `ServerDatagram`. Generate the Rust types with `prost` and the C# types with `protoc`, and record the generation commands in `README.md`. Add `.gitignore`.
  - `NetSpike` is a console app that holds the generated C# types. Its `Program.cs` stays a stub until Task 4.
  - `NetSpike.Tests` references it.
  - Both projects exclude `**/._*` from their compile items.
- [ ] **Step 2:** Rust test `writes_fixtures` writes one fixture per message and per datagram to `fixtures/rust/`, with edge values:
  - `i64::MIN` and `i64::MAX` raw coordinates;
  - an empty command list;
  - a 10-champion snapshot with and without targets;
  - a non-ASCII player name;
  - both datagrams with every field set;
  - the 23-byte challenge reply;
  - a `hello` datagram padded to exactly 1,200 bytes.
- [ ] **Step 3:** C# test `DecodesRustFixtures` reads every Rust fixture and asserts each field value. C# test `WritesFixtures` writes the same messages to `fixtures/csharp/`. Rust test `decodes_csharp_fixtures` reads them and asserts each field value.
- [ ] **Step 4:** Record whether re-encoding gives identical bytes on both sides (required: identical values; identical bytes is noted, not required).
- [ ] **Step 5:** Rust test `decode_rejects_truncated_and_garbage`:
  - decoding never panics;
  - every strict prefix of every fixture either fails to decode or decodes to a value different from the full message;
  - 1,000 seeded random byte strings and a datagram with deeply nested unknown fields cause no panic.

  `FINDINGS.md` reports how many random strings decoded without error.
- [ ] **Step 6:** Rust test `snapshot_fits_one_datagram`: a `ServerDatagram` with 10 champions and every field at its maximum encodes to at most 1,200 bytes. Record in `FINDINGS.md` these encoded sizes, next to the figures in `TRANSPORT.md`:
  - the 10-champion snapshot, with and without targets;
  - both datagrams during play;
  - the challenge reply.
- [ ] **Step 7:** Commit: `Prove Rust and C# message interop`

### Task 3: Rust server side of the transport

**Files:** `rust/src/lib.rs` and its modules, `rust/src/bin/server.rs`, `rust/tests/server.rs`

**Interfaces:**
- Produces:
  - `Server::bind(config: ServerConfig) -> io::Result<Server>`. `ServerConfig` holds the bind address and the secret rotation period (default 120 s).
  - `Server::local_addr(&self) -> SocketAddr`.
  - `Server::tick(&mut self, now: Duration)`: drains the socket, applies what arrived, then sends this tick's datagrams.
  - `Server::report(&self) -> &ServerReport`. `ServerReport` counts:
    - the inputs applied, whether they arrived in order, and the duplicates;
    - the drops per reason: size, decode, `protocol_id`, cookie, caps;
    - the challenge replies;
    - the `welcome` and snapshot datagrams sent;
    - the pending and confirmed slots.

- [ ] **Step 1:** Build the server side of the Transport rules: handshake, checks on receive, 10 slots, the 30 Hz tick, timeouts and disconnect. Each tick, the snapshot moves each champion a little towards its target, so ticks differ. The `server` binary:
  - binds `--bind` (default `127.0.0.1:7777`);
  - calls `tick` 30 times per second;
  - on exit, prints `SUMMARY role=server inputs=<n> in_order=<true|false> duplicates=<n> malformed_dropped=<n> snapshots_sent=<n>`, where `malformed_dropped` is the sum of the drops for every reason.
- [ ] **Step 2:** Tests in `rust/tests/server.rs` drive a `Server` on port 0. Raw UDP sockets play the client, and the tests call `tick` with chosen times, without sleeping. Each test is named in `TRANSPORT.md` with its assertion:
  - handshake: `short_hello_is_ignored`, `spoofed_hello_allocates_nothing`, `challenge_reply_not_larger_than_request`, `welcome_repeats_until_hello_stops`, `replayed_hello_starts_no_stream`, `old_cookie_is_rejected`, `server_full_ignores_extra_hello`;
  - checks on receive: `wrong_protocol_id_is_dropped`, `wrong_cookie_is_dropped`, `datagram_from_other_address_is_dropped`, `old_connection_datagram_is_dropped`, `oversized_datagram_is_dropped`, `oversized_fields_are_dropped`, `garbage_datagrams_are_dropped`, `receive_loop_drains_all_datagrams`;
  - play: `input_gap_and_duplicates_are_ignored`, `input_ack_is_cumulative`, `replayed_datagram_is_applied_once`, `pong_is_rate_limited`;
  - end of session, server side: `silent_peer_times_out`, `disconnect_is_immediate`.

  Corrections from the Task 1b review:
  - In `welcome_repeats_until_hello_stops`, the test socket counts the `welcome` datagrams it gets while it keeps sending `hello`: one per tick. After its first datagram without `hello`, `welcome` stops and snapshots start.
  - `oversized_fields_are_dropped` also sends 39 inputs in one datagram.
  - `garbage_datagrams_are_dropped` also checks that a confirmed client keeps getting snapshots.
  - `server_full_ignores_extra_hello` uses 11 sockets.
  - A `hello` with cookie 0 from an address that still has a slot is dropped. Only a disconnect or the 5 s timeout frees a slot: freeing it on such a `hello` would let a spoofed datagram kick a player.
- [ ] **Step 3:** Run `cargo test` in `rust/`: every test passes, with no warnings.
- [ ] **Step 4:** Commit: `Build the server side of the custom transport`

### Task 3b: Rust client and the loss tests

**Files:** `rust/src/lib.rs` and its modules, `rust/src/bin/client.rs`, `rust/src/bin/relay.rs`, `rust/tests/transport.rs`

**Interfaces:**
- Consumes: `Server` from Task 3.
- Produces:
  - `Client::connect(config: ClientConfig) -> io::Result<Client>`, `Client::tick(&mut self, now: Duration)`, `Client::state(&self) -> ClientState` (`Connecting`, `Connected` or `Disconnected(DisconnectReason)`), `Client::report(&self) -> &ClientReport`;
  - `Relay::bind(config: RelayConfig) -> io::Result<Relay>`, `Relay::run(&mut self, stop: &AtomicBool) -> RelayReport`.

- [ ] **Step 1:** `relay` forwards UDP datagrams between one client and the server.
  - Each datagram gets a one-way delay of 25 ms plus a seeded uniform jitter of 0 to 50 ms. The mean is 50 ms one way (about 100 ms round trip), and datagrams can arrive out of order.
  - 5 % of datagrams are lost.
  - The relay uses its own seeded xorshift64, so loss and jitter draw the same values in every run.
  - Flags: `--listen --server --delay-ms --jitter-ms --loss --seed`.
  - On exit, it prints `SUMMARY role=relay forwarded=<n> dropped=<n> bytes=<n>`.
- [ ] **Step 2:** Build the client side of the Transport rules.
  - `client` connects to `--server` (an IP address and port; the relay's in the tests).
  - It sends `--inputs` inputs (default 300): `client_seq` 1 to 300, one per tick, one `MoveTo` each.
  - It applies a snapshot only if its tick is newer than the last applied one.
  - On exit, it prints `SUMMARY role=client inputs_sent=<n> snapshots_received=<n> snapshots_applied=<n> stale_dropped=<n> rtt_ms_avg=<n>`.
- [ ] **Step 3:** Integration tests in `rust/tests/transport.rs` run the server, the relay and the client in-process on port 0, in real time:
  - `reliable_inputs_survive_loss`: at 5 % loss and 100 ms round trip with jitter, the server applies `client_seq` 1 to 300 exactly once, in order.
  - `stale_snapshots_are_ignored`: the client never applies a tick lower than or equal to the last applied one. It applies at least 80 % of the snapshots sent, and drops at least one stale snapshot.
  - `silent_peer_times_out`: when the client stops, the server frees its slot within 5 s. When the server stops, the client reports a disconnect within 5 s. The reason may be the input window overflow rather than the timeout.
  - The client side of `connect_without_server_times_out`, `snapshot_before_welcome_is_ignored`, `client_ignores_old_session_datagrams`, `input_window_overflow_disconnects` and `disconnect_is_immediate`, with the assertions in `TRANSPORT.md`. A test may use a raw socket in place of the server when the real server cannot produce the condition.
- [ ] **Step 4:** Record in `FINDINGS.md`:
  - the measured round trip;
  - the snapshot delivery rate;
  - the bytes per second on the wire;
  - the connect time, from the first `hello` to the first applied snapshot.
- [ ] **Step 5:** Commit: `Prove the Rust transport loop under loss`

### Task 4: C# client interop

**Files:** `csharp/NetSpike/Program.cs` and the files it needs, `csharp/NetSpike.Tests/ClientTests.cs`; the run command goes in `README.md`

- [ ] **Step 1:** The C# client does what the Rust `client` does (Task 3b, Step 2), following the Transport rules. It uses `System.Net.Sockets.Socket` and the generated C# types. Its `client_nonce` comes from `RandomNumberGenerator`. It prints the same client `SUMMARY` line as the Rust client.
- [ ] **Step 2:** The client's receive checks take the received bytes, so tests can call them without a network. xUnit tests in `ClientTests.cs` feed them:
  - a wrong `protocol_id`;
  - a wrong cookie;
  - more than 1,200 bytes;
  - garbage bytes;
  - a `welcome` datagram shorter than 1,200 bytes;
  - a challenge reply with another nonce;
  - a snapshot not newer than the last applied one;
  - a snapshot before `welcome`.

  Each one is dropped and counted, and nothing throws.
- [ ] **Step 3:** Run the C# client against the Rust server through the relay. Acceptance: the thresholds of `reliable_inputs_survive_loss`, `stale_snapshots_are_ignored` and `silent_peer_times_out` (both ways). The Rust server's counters and the C# client's output check them, and both are pasted into `FINDINGS.md`. A manual run is enough for this step: the spike is thrown away, and B2 brings the automated end-to-end tests.
- [ ] **Step 4:** Record in `FINDINGS.md` any difference with the Rust client: round trip, delivery rate, connect time, and allocations if visible.
- [ ] **Step 5:** Commit: `Prove the C# client talks to the Rust server`

### Task 5: Decision

**Files:** `FINDINGS.md`, `README.md`, `docs/server-roadmap.md`

- [ ] **Step 1:** Complete `FINDINGS.md`:
  - the decision for serialization and transport;
  - the evidence, with links to the tests and measurements;
  - the risks left open;
  - what B2 must build: the schema location, the generation pipeline, and the open questions of `TRANSPORT.md` still to settle;
  - whether the chosen serialization is also used for replay files (B5), with one sentence of reasoning.
- [ ] **Step 2:** In `README.md`, replace the "Network" and "Message serialization" rows of the Stack table with the decision. In `docs/server-roadmap.md`, mark B1 as done with a link to `FINDINGS.md`.
- [ ] **Step 3:** Commit: `Record the network decision (closes ADR-005)`
- [ ] **Step 4:** The controller updates ADR-005 in the Notion ADR page (French) with the decision and a link to `FINDINGS.md`.
