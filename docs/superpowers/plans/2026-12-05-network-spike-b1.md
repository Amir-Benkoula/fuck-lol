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
2. Reliable channel under 5 % loss and 100 ms round trip: every command arrives exactly once and in order. Test in Tasks 3 and 4.
3. A snapshot older than the last one received is ignored. Test in Tasks 3 and 4.
4. A truncated or garbage datagram does not crash the Rust server; it is dropped and counted. Test in Tasks 2 and 3.
5. A silent peer is detected as disconnected within 5 seconds on both sides. Test in Tasks 3 and 4.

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
- Next: Task 1b derives the layer's checklist from KCP. Tasks 2 to 4 are updated from that checklist before Task 2 starts.

## Spike messages

Defined in the schema, mirroring `sim-core` types without depending on the crate:

- `Hello { protocol_version: u32, player_name: string }`
- `Welcome { player_id: u8, tick_rate: u32 }`
- `Input { client_seq: u32, commands: [Command] }`, `Command = MoveTo { x_raw: i64, y_raw: i64 } | Stop`
- `Snapshot { tick: u64, champions: [Champion] }`, `Champion { id: u32, owner: u8, x_raw: i64, y_raw: i64, target: optional { x_raw: i64, y_raw: i64 } }`
- `Ping { sent_at: u64 }`, `Pong { sent_at: u64 }`

Channels: `Hello`, `Welcome`, `Input` reliable and ordered; `Snapshot`, `Ping`, `Pong` unreliable.

## File Structure

| Path | Responsibility |
|---|---|
| `spikes/b1-network/README.md` | How to install and run the prototypes |
| `spikes/b1-network/FINDINGS.md` | Comparison table, measurements, decision |
| `spikes/b1-network/schema/` | The message schema |
| `spikes/b1-network/fixtures/` | Binary message fixtures shared by both languages |
| `spikes/b1-network/rust/` | Cargo package `net-spike` (own `Cargo.toml`, not in the `server/` workspace): `src/lib.rs` (generated types, channel glue), `src/bin/server.rs`, `src/bin/client.rs`, `src/bin/relay.rs`, `tests/` |
| `spikes/b1-network/csharp/` | `NetSpike` console app and `NetSpike.Tests` xUnit project |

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

**Files:** `schema/`, `fixtures/`, `rust/src/lib.rs`, `rust/tests/codec.rs`, `csharp/NetSpike.Tests/CodecTests.cs`

- [ ] **Step 1:** Write the schema for the spike messages and generate the Rust and C# types from it with the candidate's official tooling. Record the generation commands in `README.md`.
- [ ] **Step 2:** Rust test `writes_fixtures` writes one fixture per message to `fixtures/rust/`, with edge values: `i64::MIN` and `i64::MAX` raw coordinates, an empty command list, a 10-champion snapshot with and without targets, a non-ASCII player name.
- [ ] **Step 3:** C# test `DecodesRustFixtures` reads every Rust fixture and asserts each field value. C# test `WritesFixtures` writes the same messages to `fixtures/csharp/`. Rust test `decodes_csharp_fixtures` reads them and asserts each field value.
- [ ] **Step 4:** Record whether re-encoding gives identical bytes on both sides (required: identical values; identical bytes is noted, not required).
- [ ] **Step 5:** Rust test `decode_rejects_truncated_and_garbage`: every fixture cut at each length, and 1,000 seeded random byte strings, return an error and never panic.
- [ ] **Step 6:** Record in `FINDINGS.md` the encoded size of the 10-champion snapshot (with and without targets) against the 1,200-byte limit.
- [ ] **Step 7:** Commit: `Prove Rust and C# message interop`

### Task 3: Transport loop in Rust

**Files:** `rust/src/bin/server.rs`, `client.rs`, `relay.rs`, `rust/tests/transport.rs`

- [ ] **Step 1:** `relay` forwards UDP datagrams between a client and the server with a configurable one-way delay (default 50 ms) and loss rate (default 5 %), using its own seeded xorshift64 so runs are reproducible.
- [ ] **Step 2:** `server` listens on `127.0.0.1:7777`, answers `Hello` with `Welcome` (reliable), sends a `Snapshot` at 30 Hz (unreliable, tick increasing), receives `Input` (reliable), answers `Ping` with `Pong`, and counts dropped malformed datagrams.
- [ ] **Step 3:** `client` connects through the relay, sends 300 `Input` messages with `client_seq` 1 to 300 at 30 Hz, and applies a snapshot only if its tick is newer than the last applied one.
- [ ] **Step 4:** Integration test `reliable_inputs_survive_loss`: through the relay at 5 % loss and 100 ms round trip, the server receives `client_seq` 1 to 300 exactly once, in order.
- [ ] **Step 5:** Integration test `stale_snapshots_are_ignored`: the client never applies a tick lower than or equal to the last applied one, and applies at least 80 % of the snapshots sent.
- [ ] **Step 6:** Integration test `garbage_datagrams_are_dropped`: 1,000 random datagrams sent straight to the server leave it running and increment its counter.
- [ ] **Step 7:** Integration test `silent_peer_times_out`: when the client stops, the server reports the disconnection within 5 seconds, and the reverse.
- [ ] **Step 8:** Record in `FINDINGS.md` the measured round trip, snapshot delivery rate and bytes per second on the wire.
- [ ] **Step 9:** Commit: `Prove the Rust transport loop under loss`

### Task 4: C# client interop

**Files:** `csharp/NetSpike/Program.cs` and the files it needs; the run command goes in `README.md`

- [ ] **Step 1:** The C# client does what the Rust `client` does (Task 3, Step 3), with the chosen C# transport library and the generated C# types.
- [ ] **Step 2:** Run it against the Rust server through the relay. Acceptance: the same thresholds as Task 3, Steps 4, 5 and 7, checked by the Rust server's counters and the C# client's output, pasted into `FINDINGS.md`. A manual run is enough here: the spike is thrown away, and B2 brings the automated tests.
- [ ] **Step 3:** Record in `FINDINGS.md` any difference with the Rust client (round trip, delivery rate, allocations if visible).
- [ ] **Step 4:** Commit: `Prove the C# client talks to the Rust server`

### Task 5: Decision

**Files:** `FINDINGS.md`, `README.md`, `docs/server-roadmap.md`

- [ ] **Step 1:** Complete `FINDINGS.md`: decision for serialization and transport, evidence (links to the tests and measurements), risks left open, what B2 must build (schema location, generation pipeline, channel mapping).
- [ ] **Step 2:** In `README.md`, replace the "Network" and "Message serialization" rows of the Stack table with the decision. In `docs/server-roadmap.md`, mark B1 as done with a link to `FINDINGS.md`.
- [ ] **Step 3:** Commit: `Record the network decision (closes ADR-005)`
- [ ] **Step 4:** The controller updates ADR-005 in the Notion ADR page (French) with the decision and a link to `FINDINGS.md`.
