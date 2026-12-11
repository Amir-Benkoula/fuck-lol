# Network spike (B1): findings

Goal: pick the message serialization and the UDP transport between the Rust server and the Unity client.
Checked on 2026-12-09. Plan: [network-spike-b1](../../docs/superpowers/plans/2026-12-05-network-spike-b1.md).

Rules for this file: every claim has a link; "not found" means I searched and found nothing (the search is named); text marked "derived" or "estimate" is my own reasoning, not a source. Dates are YYYY-MM-DD.

## Decision

Recorded on 2026-12-10. Amir decided the serialization and the transport on 2026-12-09 ([plan][d-plan]); Amir confirmed Protobuf for replay files on 2026-12-11 ([Replay files (B5)][d-replay]). The task sections below are the evidence.

- **Serialization:** Protobuf (proto3), with `prost` 0.14.6 in Rust and Google.Protobuf 3.36.2 in C#, the versions the spike pins ([Versions and toolchain][d-t2-versions]).
- **Transport:** our own UDP layer, written in Rust and in C#, built and tested against the checklist in [TRANSPORT.md][d-tm]. Its packet envelope is in the same Protobuf schema as the messages ([`schema/spike.proto`][d-schema]).
- **Fallback:** KCP (a vendored kcp2k plus our own Rust framing), documented in [KCP: what kcp2k adds on top of raw KCP][d-kcp]. Inputs travel on kcp2k's unreliable channel (channel byte 2), and each datagram carries every unacked input, as our layer does. That channel has no resend, no ordering and no wait ([kcp2k channels][d-kcp]). Inputs never use the reliable channel during play: it costs per packet, because it holds later messages behind a lost one (M7), waits on the resend timer (M10 to M12) and stalls on a full window (M14, M15) ([TRANSPORT.md][d-tm-kcp]). This is Amir's decision of 2026-12-11.
- **Why not a library:** no transport library passed the hard requirements as written ([Ranking, Transport][d-rank]). That ranking predates the decision. What sets the chosen layer apart: one schema covers the envelope and the messages, so both sides are byte-compatible by construction, and no third-party framing has to be reproduced byte for byte in Rust ([kcp2k's framing][d-kcp]). The fallback now avoids head-of-line blocking too, because its inputs use the unreliable channel.
- **Latency cost:** none per packet, for the chosen layer and for the fallback as decided (inputs on the unreliable channel). No chosen item in TRANSPORT.md costs per packet, and the handshake costs connection time only ([TRANSPORT.md][d-tm], [open question 4][d-tm-oq]). The connect time was measured from the first `hello` to the first applied snapshot, through the relay: 403.3 ms with the Rust client and 407.4 ms with the C# client. That is about three round trips, as TRANSPORT.md expects ([Task 3b, measurements][d-3b-meas], [Task 4, differences][d-4-diff]).

### Evidence

- **Same values and same bytes in Rust and C# (Review Focus 1).** Each language writes the 14 [fixtures][d-fixtures], and the other decodes them to the same values; both encoders produce identical bytes. Tests: `decodes_csharp_fixtures` in [`codec.rs`][d-rs-codec] and `DecodesRustFixtures` in [`CodecTests.cs`][d-cs-codec] ([Task 2][d-t2-proven]).
- **One schema for both languages.** [`schema/spike.proto`][d-schema] generates the Rust types through `prost-build`, run by [`rust/build.rs`][d-build-rs], and the C# types through `protoc` ([Task 2][d-t2-proven]).
- **A 10-champion snapshot fits one datagram.** The largest server datagram during play is 539 B, 45 % of the 1,200 B limit; a typical one is 464 B. The largest client datagram, with 38 one-command inputs, is 1,180 B. `snapshot_fits_one_datagram` in [`codec.rs`][d-rs-codec] asserts that both stay at or under 1,200 B ([Task 2, sizes][d-t2-sizes]).
- **Bad input is dropped, never a crash (Review Focus 4).** No truncated, random or deeply nested input made the decoder panic (`decode_rejects_truncated_and_garbage` in [`codec.rs`][d-rs-codec]; [Task 2, Step 5][d-t2-garbage]). The server drops and counts 1,000 random datagrams, and its connected client keeps getting snapshots (`garbage_datagrams_are_dropped` in [`server.rs`][d-rs-server]).
- **The handshake stores nothing before the cookie returns.** 1,000 padded `hello` datagrams with cookie 0, from 1,000 ports, create no slot and get one 23 B reply each (`spoofed_hello_allocates_nothing`). A full server ignores an 11th client, and the first 10 keep playing (`server_full_ignores_extra_hello`). Both are among the 21 server tests in [`server.rs`][d-rs-server] ([Task 3, tests][d-t3-tests]).
- **Inputs arrive exactly once and in order under loss (Review Focus 2).** Through the relay (about 100 ms round trip, 5 % loss, and jitter that reorders datagrams), the client creates 300 inputs, the server applies 300, the client's highest ack is 300, and the relay drops datagrams in both directions (`reliable_inputs_survive_loss` in [`transport.rs`][d-rs-transport]; [Task 3b][d-3b-built]). The server applies only the input after the last one applied, so 300 applied means each input once, in order (derived).
- **Stale snapshots are ignored (Review Focus 3).** The applied tick never goes down, at least one late snapshot is dropped, and at least 80 % of the snapshots sent are applied (`stale_snapshots_are_ignored` and `snapshot_not_newer_is_not_applied` in [`transport.rs`][d-rs-transport], `SnapshotNotNewerIsNotApplied` in [`ClientTests.cs`][d-cs-client]). In the manual runs, the Rust client applied 270 of 304 snapshots and the C# client 268 of 305 ([Task 3b, measurements][d-3b-meas], [Run A][d-4-runa]).
- **A silent peer is detected (Review Focus 5).** The server frees a slot 5 s after its last accepted datagram, checked to the millisecond (`silent_peer_times_out` in [`server.rs`][d-rs-server]). Through the relay in real time, a silent client loses its slot after about 5 s. The Rust client reports a silent server within 5.2 s, by its timeout or its input window (`silent_peer_times_out` in [`transport.rs`][d-rs-transport]). In run B, the server freed the C# client's slot 5.060 s after the client's last send, and the C# client timed out 5.062 s after the last datagram it read ([Run B][d-4-runb]).
- **The C# client works with the Rust server.** 13 xUnit tests pass: the 11 receive-check tests in [`ClientTests.cs`][d-cs-client] and the 2 codec tests ([Task 4][d-4-built]). In run A, through the relay, the Rust server applied all 300 inputs of the C# client, and the client saw them all acked ([Run A][d-4-runa]).
- **The C# side builds at Unity's API level.** The generated types and the C# client build for `netstandard2.1` at C# 9, with 0 warnings and 0 errors ([`NetSpike.Unity.csproj`][d-cs-unity]; [Task 4][d-4-built]).
- **Bandwidth and connect time per client.** In steady state, with IPv4 and UDP headers, a client receives 13.8 KB/s and sends 4.6 KB/s, with the Rust client and with the C# client alike; TRANSPORT.md derived 14.8 and 4.6 KB/s. Connecting takes 403.3 ms (Rust client) and 407.4 ms (C# client), and costs 10.0 KB up and 5.4 KB down, once per connection ([Task 3b, measurements][d-3b-meas], [Task 4, differences][d-4-diff]).
- **Licenses.** `prost` is Apache-2.0 and Google.Protobuf BSD-3-Clause ([Serialization candidates][d-ser]). The four crates added in Task 3 are MIT OR Apache-2.0 ([Task 3, dependencies][d-t3-deps]).

### Risks left open

- **IL2CPP.** The `netstandard2.1` build proves the API surface and C# 9, not the behaviour at run time under IL2CPP ([Task 4][d-4-built]; [Task 2, IL2CPP][d-t2-il2cpp]). Google.Protobuf builds its descriptors by reflection over the generated properties, which [`Spike.cs`][d-cs-generated] names as strings (derived; [`ReflectionUtil.cs`][pb-reflutil]). Unity's code stripping cannot always detect reflection use, and `link.xml` or `[Preserve]` keeps the code ([Unity manual][unity-strip]). Check it with an IL2CPP player build when the Unity client resumes.
- **C# allocations.** The C# client allocates about 2.2 KB per tick in steady state (2,156 B, about 65 KB/s), and nothing was optimised ([Task 4, differences][d-4-diff]). This is work for Unity's garbage collector, whose pauses kcp2k avoids with a segment pool (TRANSPORT.md [M23][d-tm-kcp]).
- **Short `welcome`.** The C# client drops a `welcome` datagram shorter than 1,200 B, as TRANSPORT.md [M19][d-tm-kcp] asks. The Rust client lacks this check and accepts it ([Task 4, differences][d-4-diff]).
- **Receive buffer.** The server requests a 1 MiB receive buffer and got it on macOS ([Task 3, receive buffer][d-t3-buffer]). Linux may cap the request (TRANSPORT.md [G3 and G4][d-tm-g]). The spike server prints the size it got, but does not warn when it is smaller, as G4 asks ([`rust/src/bin/server.rs`][d-bin-server]).
- **Single runs on loopback.** The network measurements come from single runs on macOS loopback, through the relay's simulated network ([Task 3b, manual run][d-3b-run], [Run A][d-4-runa], [Run B][d-4-runb]). No run was made on a real network.
- **Encryption and connect tokens.** Both are out of scope for B1. The cookie travels in clear, so an on-path attacker can read it, forge or replay datagrams, and inject inputs (TRANSPORT.md, [open question 10][d-tm-oq]).
- **`prost` maintenance.** Its README flags it "passively-maintained", though releases continue: 0.14.6 came out on 2026-11-12 ([Serialization candidates][d-ser]).
- **Other deferred items of [TRANSPORT.md][d-tm]:** C18 and G15 (a Windows server and a Windows run), C19 and G2 (IPv6), G8 (binding to all addresses), G16 (DNS) and E3 (a limit of peers per IP). G1, G9, E7, E10, A3 and A4 depend on the open questions below; A9 is left to the network (answer to question 11).

### What B2 must build

- **Schema location:** one `.proto` source in `protocol/` at the repository root ([README, principle 4][d-readme-principles]; [roadmap B2][d-roadmap-b2]). The spike's [`schema/spike.proto`][d-schema] is its starting point (derived). Keep its conventions: coordinates as raw Q32.32 integers ([roadmap A1][d-roadmap-a1]) in `sfixed64` fields, and `u8` values as `uint32`, where a value above 255 is a decode error ([TRANSPORT.md, packet envelope][d-tm-envelope]).
- **Generation pipeline:**
  - Rust: `prost-build`, run from a `build.rs` in `server/protocol`, as the spike's [`rust/build.rs`][d-build-rs] does ([roadmap B2][d-roadmap-b2]).
  - C#: `protoc --csharp_out` into `client/Assets/`, when client work resumes ([roadmap B2][d-roadmap-b2]; [README, `protocol/`][d-readme-protocol]). Generated files are never edited by hand ([README, principle 7][d-readme-principles]).
  - Versions: `prost` and `prost-build` 0.14.6 (exact), with C# code at C# 9, the level Unity supports ([Versions and toolchain][d-t2-versions]). `protoc` 29.3 was a spike convenience, and the generator that matches Google.Protobuf 3.36.2 is `protoc` 36.2 ([Serialization candidates][d-ser]). B2 picks the `protoc` and Google.Protobuf pair deliberately; the spike proves only that `protoc` 29.3 output runs on Google.Protobuf 3.36.2 ([Versions and toolchain][d-t2-versions]).
- **Input window:** disconnect when the next datagram would exceed 1,200 B, or when 38 inputs are unacked, whichever comes first. This is Amir's rule for [question 1][d-tm-oq] (the unacked inputs no longer fit in one datagram); the spike counted inputs only, which is the same rule only for one-command inputs ([TRANSPORT.md, M13][d-tm-kcp]). With 4-command inputs, 96 B each ([TRANSPORT.md, bytes per field][d-tm-bytes]), 12 fit: about 0.4 s at one input per tick (derived).
- **Open questions of TRANSPORT.md still to settle.** Amir's answers of 2026-12-09 leave five of them open for B2 ([open questions][d-tm-oq]):
  - 2: create an input every tick, as the spike does, or only on a player command. The answer to question 1 (disconnect on window overflow) is revisited with it, with the 12-input bound of the input-window bullet above.
  - 3: the congestion response. B1 has none, while RFC 8085 asks for one; every option other than a circuit breaker costs per packet.
  - 6: whether a Unity client runs its network loop on its own thread, so that a main-thread stall over 5 s, such as a scene load, does not disconnect it.
  - 7: whether a connection can move to a new address, or the client reconnects, as in B1.
  - 10: when connect tokens and encryption come in, against slot squatting and the clear-text cookie.
- **Follow-ups named in Amir's answers:** a `Reject` message, so that a refused client learns why (question 5), and the encryption whose authentication tag covers integrity, in place of a CRC32 (question 8).

### Replay files (B5)

Protobuf too. Amir confirmed this on 2026-12-11, and the roadmap already plans one serialization for network messages and replay files ([roadmap B1][d-roadmap-b1], [sync point 3][d-roadmap-sync]). Network messages and replays then share one schema source and one toolchain, already proven in Rust and in C# ([Task 2][d-t2-proven]). The replay checksum stays computed over the simulation state's fixed byte encoding ([roadmap][d-roadmap-adr], [`checksum.rs`][d-checksum]), never over Protobuf bytes, because Protobuf's output is not canonical ([protobuf.dev][d-pb-canonical]).

[d-plan]: ../../docs/superpowers/plans/2026-12-05-network-spike-b1.md#candidates
[d-replay]: #replay-files-b5
[d-tm]: TRANSPORT.md
[d-tm-kcp]: TRANSPORT.md#kcp-core-ikcpc-and-kcp2ks-kcpcs
[d-tm-g]: TRANSPORT.md#kcp2k-open-issues-and-pull-requests
[d-tm-envelope]: TRANSPORT.md#packet-envelope
[d-tm-bytes]: TRANSPORT.md#bytes-per-field
[d-tm-oq]: TRANSPORT.md#open-questions-for-amir
[d-schema]: schema/spike.proto
[d-build-rs]: rust/build.rs
[d-bin-server]: rust/src/bin/server.rs
[d-fixtures]: fixtures/
[d-rs-codec]: rust/tests/codec.rs
[d-rs-server]: rust/tests/server.rs
[d-rs-transport]: rust/tests/transport.rs
[d-cs-codec]: csharp/NetSpike.Tests/CodecTests.cs
[d-cs-client]: csharp/NetSpike.Tests/ClientTests.cs
[d-cs-unity]: csharp/NetSpike.Unity/NetSpike.Unity.csproj
[d-cs-generated]: csharp/NetSpike/Generated/Spike.cs
[d-kcp]: #kcp-what-kcp2k-adds-on-top-of-raw-kcp
[d-rank]: #transport
[d-ser]: #serialization-candidates
[d-t2-proven]: #what-was-proven
[d-t2-garbage]: #truncated-and-garbage-input-step-5
[d-t2-sizes]: #sizes-step-6
[d-t2-versions]: #versions-and-toolchain
[d-t2-il2cpp]: #il2cpp
[d-t3-tests]: #tests
[d-t3-buffer]: #receive-buffer-obtained
[d-t3-deps]: #dependencies
[d-3b-built]: #what-was-built-1
[d-3b-run]: #manual-run-release-binaries-defaults-seed-1-client-with-300-inputs
[d-3b-meas]: #measurements
[d-4-built]: #what-was-built-2
[d-4-runa]: #run-a-release-binaries-defaults-seed-1-300-inputs-through-the-relay
[d-4-runb]: #run-b---silent-after-3-a-silent-peer-both-ways
[d-4-diff]: #differences-with-the-rust-client-task-3b-run-same-defaults-and-seed
[d-readme-principles]: ../../README.md#principles-to-follow
[d-readme-protocol]: ../../README.md#protocol
[d-roadmap-a1]: ../../docs/server-roadmap.md#a1-simulation-foundation
[d-roadmap-adr]: ../../docs/server-roadmap.md#decisions-to-record-in-the-adr-page
[d-roadmap-b1]: ../../docs/server-roadmap.md#b1-network-spike-time-boxed-2-days-done
[d-roadmap-b2]: ../../docs/server-roadmap.md#b2-protocol
[d-roadmap-sync]: ../../docs/server-roadmap.md#sync-points-between-the-two-developers
[d-checksum]: ../../server/sim-core/src/checksum.rs
[d-pb-canonical]: https://protobuf.dev/programming-guides/serialization-not-canonical/

## Transport candidates

Excluded before research (not re-checked): LiteNetLib, QUIC, renet. I found no evidence against those reasons.

| Criterion | KCP (kcp2k on C#, we write the Rust side) | ENet (stock ENet on Rust, binding to be chosen for C#) | Custom layer |
|---|---|---|---|
| Latest release and date | kcp2k: no releases (Releases section empty, `releases.atom` has 0 entries) and no tags (`tags.atom` has 0 entries) [kcp2k-web] [kcp2k-tags-feed]; last commit 66efda6 on 2024-10-12; `VERSION.txt` says V1.41 (2024-04-28) [kcp2k-repo] [kcp2k-version]. Rust `kcp` 0.6.0 (2025-06-11) [kcp-crate] | Rust: `rusty_enet` 0.4.1 (2026-11-01) [rusty-rel]; `enet` 0.3.0 (2022-03-30) [enet-crate]; `enet-sys` 1.0.5 (2026-03-16) [enet-sys-crate]. C#: ENet-CSharp tag 2.5.3 (2025-07-03), NuGet only to 2.4.8 [encs-tags] [encs-nuget]. Upstream ENet v1.3.18 (2024-04-15) [enet-tags] | N/A (ours) |
| Maintenance signs | kcp2k: no commit for 26 months; Mirror's embedded copy last changed 2024-10-12 too; 19 open issues and 6 open pull requests (Issues tab shows 19) [kcp2k-web]; #67 open since 2025-05-26 with 0 comments; PR #68 opened 2026-12-03, 0 comments [kcp2k-repo] [kcp2k-issues] [mirror-kcp2k-log]. Mirror itself is active (push 2026-11-18) [mirror-repo]. Rust `kcp`: last commit 2025-06-11, 2 open issues [kcp-crate] | `rusty_enet`: 1 open issue and 2 open pull requests [rusty-web], 0.4.0 to 0.4.1 gap of 6 months [rusty-rel] [rusty-issues]. `enet` crate: "passively-maintained", last push 2022-06-11 [enet-rs]. `enet-sys`: pushed 2026-03-16 [enet-sys-repo]. ENet-CSharp: no archived banner, last commit 2025-07-03, but the Issues tab is not shown on the repo page, so issues are off and "0 open" means nothing [encs-web]; its fork README says it was once archived [encs-repo] [sg-encs]. Upstream ENet: commit 2026-06-23, 103 open issues [enet-repo] | N/A (ours) |
| License | kcp2k MIT [kcp2k-repo]; `kcp` MIT [kcp-crate] | `rusty_enet` MIT; `enet` Apache-2.0 OR MIT; `enet-sys` MIT; ENet-CSharp MIT; ENet MIT [rusty-rel] [enet-crate] [enet-sys-crate] [encs-repo] [enet-repo] | N/A (ours) |
| Unity status | kcp2k: pure C#, no native plugin. README says "works perfectly with Unity" via Mirror's KcpTransport; Mirror docs: all platforms except WebGL [kcp2k-readme] [mirror-kcp-docs]. netstandard2.1 / IL2CPP / mobile: not found (searched kcp2k README, repo tree, Mirror docs); the repo has no csproj, Mirror ships it as source with an asmdef [kcp2k-tree] [mirror-asmdef] | Native plugin needed on every platform. ENet-CSharp: csproj targets netstandard2.1; native libs prebuilt only for Windows, Linux, macOS x64; Android and iOS built by us (iOS: static `libenet.a`, `__Internal`) [encs-csproj] [encs-readme] [encs-ios]. IL2CPP: not found (no IL2CPP text, no `MonoPInvokeCallback` in `ENet.cs`) [encs-cs] | N/A (ours) |
| Wire-compatibility evidence (exact pair) | Pair: kcp2k V1.41 (C#) with Rust `kcp` 0.6.0 plus framing we write. No published Rust crate speaks kcp2k's framing: `kcp2k-rust` 1.0.7 diverges (see note), `kcp`, `tokio_kcp`, `kcp-rs`, `kcp-io` are plain KCP [kcp2k-rust-common] [tokio-kcp]. Third-party proof that kcp2k is not raw KCP: issue #37 (a Go port exists) [kcp2k-issues]. Both kcp2k's `Kcp.cs` and `kcp` are translations of `kcp.c` (24-byte header on both) [kcp2k-readme] [kcp-readme] [kcp-rs-src]. Same bytes: not proven, Task 3 and 4 must prove | Pair A: `rusty_enet` 0.4.x (transpile of ENet 1.3.18, commit 2662c0d) with ENet-CSharp 2.5.3: not compatible, see note. Pair B: `rusty_enet` or `enet`/`enet-sys` (vendors lsalzman/enet) with a thin P/Invoke wrapper of ours over stock ENet: compatible by construction (same C protocol code), but no maintained C# wrapper of stock ENet exists. No interop test between `rusty_enet` and C ENet: not found (searched repo tree, CI, issues) [rusty-readme] [enet-sys-mod] [rusty-tree] | we write it |
| Reliable and unreliable channels | Reliable ordered: KCP, via channel byte 1. Unreliable: raw datagram, channel byte 2, not sequenced, no resend, no dedup. Receiver calls `OnData` directly; a late snapshot is delivered. Review Focus 3 must be done by our `tick` check [kcp2k-peer] [kcp2k-channel] | Up to 255 channels. Reliable ordered per channel. Unreliable is sequenced: ENet drops an unreliable packet whose sequence number is not newer than the last on that channel (`peer.c` discards it); `UNSEQUENCED` flag is the opt-out. This gives Review Focus 3 for free [enet-peer-c] [enet-h] | we write it |
| Fragmentation and MTU | Reliable: KCP fragments (max 255 fragments; max message about `(MTU-24-5)*(rcv_wnd-1)-1`). Unreliable: no fragmentation, max `MTU-6`. Default MTU 1200 [kcp2k-peer] [kcp2k-kcpcs]. Overhead: reliable 5+24 = 29 B per datagram plus 1 B message type; unreliable 5+1 = 6 B. A 1,200 B datagram carries at most 1,194 B of snapshot (derived) | Reliable and unreliable messages are fragmented by ENet; unreliable fragments need the `UNRELIABLE_FRAGMENT` flag. Upstream default MTU 1392, min 576, max 4096; we would set 1200. Overhead per datagram: header 4 B (peer id + sent time) plus command 8 B for unreliable (6 B for reliable) [enet-h] [enet-protocol-h]. Payload of one unreliable packet at MTU 1200: at most 1,188 B (derived) | we write it |
| Encryption options | None in kcp2k. Mirror has a separate `Encryption` transport wrapper, not usable outside Mirror [mirror-enc] | None in ENet (README says encryption is left to the application). Optional CRC32 checksum and range-coder compression exist [rusty-readme] [rusty-tree] | we write it (out of scope for B1) |
| Disconnect detection (Review Focus 5) | `KcpConfig.Timeout` default 10,000 ms; ping every 1,000 ms (constant `PING_INTERVAL`, not configurable); any received message resets the timer; plus `dead_link` after 20 resends. Disconnect is 5 unreliable datagrams. Timeout is a runtime config on the C# side; we write the Rust side, so 5 s or less is feasible on both sides (for example 4,000 ms) [kcp2k-config] [kcp2k-peer] | `enet_peer_timeout(limit, min, max)` and `enet_peer_ping_interval`; defaults 32 / 5,000 ms / 30,000 ms, ping 500 ms. A silent peer times out once an unacked reliable command is older than `max`, or older than `min` with the resend limit reached. To get 5 s or less set `min` and `max` below 5,000. Available in upstream C and in `rusty_enet` (`Peer::set_timeout`, `set_ping_interval`) [enet-h] [enet-protocol-c] [enet-peer-c] [rusty-peer] | we write it |

[kcp2k-repo]: https://github.com/MirrorNetworking/kcp2k
[kcp2k-web]: https://github.com/MirrorNetworking/kcp2k
[kcp2k-tags-feed]: https://github.com/MirrorNetworking/kcp2k/tags.atom
[rusty-web]: https://github.com/jabuwu/rusty_enet
[encs-web]: https://github.com/nxrighthere/ENet-CSharp
[kcp2k-readme]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/README.md
[kcp2k-version]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/VERSION.txt
[kcp2k-tree]: https://github.com/MirrorNetworking/kcp2k/tree/66efda6/kcp2k/kcp2k
[kcp2k-issues]: https://github.com/MirrorNetworking/kcp2k/issues/37
[kcp2k-peer]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/highlevel/KcpPeer.cs
[kcp2k-channel]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/highlevel/KcpChannel.cs
[kcp2k-config]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/highlevel/KcpConfig.cs
[kcp2k-kcpcs]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/kcp/Kcp.cs
[mirror-repo]: https://github.com/MirrorNetworking/Mirror
[mirror-kcp2k-log]: https://github.com/MirrorNetworking/Mirror/commits/master/Assets/Mirror/Transports/KCP/kcp2k
[mirror-kcp-docs]: https://mirror-networking.gitbook.io/docs/manual/transports/kcp-transport
[mirror-asmdef]: https://github.com/MirrorNetworking/Mirror/blob/master/Assets/Mirror/Transports/KCP/kcp2k/KCP.asmdef
[mirror-enc]: https://github.com/MirrorNetworking/Mirror/tree/master/Assets/Mirror/Transports/Encryption
[kcp-crate]: https://crates.io/api/v1/crates/kcp
[kcp-readme]: https://github.com/Matrix-Zhang/kcp/blob/v0.6.0/README.md
[kcp-rs-src]: https://github.com/Matrix-Zhang/kcp/blob/v0.6.0/src/kcp.rs
[tokio-kcp]: https://crates.io/api/v1/crates/tokio_kcp
[kcp2k-rust-common]: https://github.com/xintujing/kcp2k-rust/blob/114bcbc/src/kcp2k_common.rs
[rusty-readme]: https://github.com/jabuwu/rusty_enet/blob/0.4.1/README.md
[rusty-rel]: https://crates.io/api/v1/crates/rusty_enet
[rusty-issues]: https://github.com/jabuwu/rusty_enet/issues
[rusty-tree]: https://github.com/jabuwu/rusty_enet/tree/0.4.1
[rusty-peer]: https://github.com/jabuwu/rusty_enet/blob/0.4.1/src/peer.rs
[enet-crate]: https://crates.io/api/v1/crates/enet
[enet-rs]: https://github.com/futile/enet-rs
[enet-sys-crate]: https://crates.io/api/v1/crates/enet-sys
[enet-sys-repo]: https://github.com/ruabmbua/enet-sys
[enet-sys-mod]: https://github.com/ruabmbua/enet-sys/blob/master/.gitmodules
[encs-repo]: https://github.com/nxrighthere/ENet-CSharp
[encs-tags]: https://github.com/nxrighthere/ENet-CSharp/tags
[encs-nuget]: https://www.nuget.org/packages/ENet-CSharp
[encs-readme]: https://github.com/nxrighthere/ENet-CSharp/blob/2.5.3/README.md
[encs-csproj]: https://github.com/nxrighthere/ENet-CSharp/blob/2.5.3/Source/Managed/ENet-CSharp.csproj
[encs-ios]: https://github.com/nxrighthere/ENet-CSharp/blob/2.5.3/Source/Native/build-ios.sh
[encs-cs]: https://github.com/nxrighthere/ENet-CSharp/blob/2.5.3/Source/Managed/ENet.cs
[sg-encs]: https://github.com/SoftwareGuy/ENet-CSharp
[enet-repo]: https://github.com/lsalzman/enet
[enet-tags]: https://github.com/lsalzman/enet/tags
[enet-h]: https://github.com/lsalzman/enet/blob/v1.3.18/include/enet/enet.h
[enet-protocol-h]: https://github.com/lsalzman/enet/blob/v1.3.18/include/enet/protocol.h
[enet-protocol-c]: https://github.com/lsalzman/enet/blob/v1.3.18/protocol.c
[enet-peer-c]: https://github.com/lsalzman/enet/blob/v1.3.18/peer.c

### KCP: what kcp2k adds on top of raw KCP

Source: kcp2k at 66efda6 ([KcpPeer.cs][kcp2k-peer], [KcpHeader.cs][kcp2k-header], [KcpChannel.cs][kcp2k-channel], [KcpConfig.cs][kcp2k-config], [KcpServerConnection.cs][kcp2k-conn], [KcpClient.cs][kcp2k-client], [Utils.cs][kcp2k-utils]). Integers are little-endian.

- **Datagram layout:** `[channel: 1 B][cookie: u32][payload]`. Channel is `1` reliable or `2` unreliable. The cookie is in every datagram, both directions.
- **Reliable payload:** a normal KCP segment stream (24 B KCP header, conv fixed to 0, `new Kcp(0, ...)`). The KCP MTU is set to `MTU - 5`. Inside the KCP message the first byte is the kcp2k type: `Hello=1`, `Ping=2`, `Data=3`, `Pong=4`. `Pong=4` skips `Data=3` on purpose (backwards-compatibility comment). Ping and Pong carry a 4-byte timestamp. Hello is empty.
- **Unreliable payload:** `[type: 1 B][data]`, type `Data=4` or `Disconnect=5`. No sequence number, no ack, no resend. Unreliable data received before authentication is dropped silently.
- **Handshake:** the client sends Hello over reliable with cookie 0. The server makes a random cookie per connection (`RNGCryptoServiceProvider`), and its datagrams carry it. The client adopts the first non-zero cookie it sees and drops later mismatches. The server becomes Authenticated on the client's Hello, sends its own Hello, and drops datagrams with a wrong cookie.
- **Keepalive and timeout:** Ping every 1,000 ms over reliable; the Pong reply is rate-limited to once per 1,000 ms. Disconnect when nothing was received for `Timeout` ms (default 10,000), or on KCP `dead_link` (20 resends by default).
- **Disconnect:** 5 rapid unreliable `Disconnect` datagrams (not reliable, so they get out even if the socket closes at once).
- **Default KCP settings** in `KcpConfig`: `NoDelay=true`, `Interval=10` ms, `FastResend=0`, congestion window off, send window 32, receive window 128, `MTU=1200`, `Timeout=10000`, `MaxRetransmits=20`. Mirror's `KcpTransport` overrides some: `FastResend=2`, windows 4096, `MaxRetransmit=40` [mirror-transport].
- **Usable without Mirror:** yes. the README says it works with netcore and Unity, and the repo ships a console example with no Mirror reference [kcp2k-readme] [kcp2k-example]. Unity use outside Mirror means we vendor the source (a NuGet package for upstream kcp2k: not found; searched crates.io and the repo tree).
- **Rust crates and kcp2k framing:** `kcp` 0.6.0 (2025-06-11, MIT) is a Rust translation of `kcp.c`, with `set_nodelay`, `set_mtu`, `set_wndsize`, `update`, `input`, `send`, `recv` [kcp-rs-src]. `tokio_kcp` 0.9.8 (2024-07-10), `kcp-rs` 0.2.6 (2026-07-09) and `kcp-io` 0.0.7 (2026-10-26) are plain KCP, not kcp2k. `kcp2k-rust` 1.0.7 (2025-12-29, single author, no tests, license via `license-file`) copies kcp2k's names but is not wire-compatible: no `Pong=4`, an extra unreliable `Ping=6`, default `timeout` 2,000 ms [kcp2k-rust-common] [kcp2k-rust-config] [kcp2k-rust-tree]. It fails the "no almost-compatible port" rule. The crates.io `kcp2k` 0.0.1-beta points to a repo that holds C# only [kcp2k-xin]. None implements kcp2k's framing exactly.
- **Work to reproduce in Rust (estimate):** one state machine (about 400 to 600 lines) over the `kcp` crate: channel byte and cookie on every datagram, Hello handshake, Ping/Pong, timeout, 5x Disconnect, unreliable pass-through. About 2 to 3 days with byte-level interop tests against kcp2k. The risk is not size, it is byte exactness of the KCP segments between two separate KCP translations.

[kcp2k-header]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/highlevel/KcpHeader.cs
[kcp2k-conn]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/highlevel/KcpServerConnection.cs
[kcp2k-client]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/highlevel/KcpClient.cs
[kcp2k-utils]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k/kcp/Utils.cs
[kcp2k-example]: https://github.com/MirrorNetworking/kcp2k/blob/66efda6/kcp2k/kcp2k.Example/Program.cs
[mirror-transport]: https://github.com/MirrorNetworking/Mirror/blob/master/Assets/Mirror/Transports/KCP/KcpTransport.cs
[kcp2k-rust-config]: https://github.com/xintujing/kcp2k-rust/blob/114bcbc/src/kcp2k_config.rs
[kcp2k-rust-tree]: https://github.com/xintujing/kcp2k-rust/tree/114bcbc
[kcp2k-xin]: https://github.com/xintujing/kcp2k

### ENet: which pair is wire-compatible

- **ENet-CSharp (nxrighthere) does not speak stock ENet.** Its README calls itself "an independent ENet implementation with a modified protocol" [encs-readme]. The code confirms wire differences against upstream v1.3.18: the header flag `SENT_TIME` is bit 14 instead of bit 15 and the `COMPRESSED` flag is gone; the checksum callback is 64-bit (`enet_crc64`) instead of 32-bit (`enet_crc32`); default MTU is 1280 instead of 1392; ping interval is 250 ms instead of 500 ms [encs-enet-h] [enet-h] [enet-protocol-h]. The first difference changes the header bytes of every datagram, so Rust `rusty_enet` and ENet-CSharp cannot talk.
- **Forks do not help.** `SoftwareGuy/ENet-CSharp` (the one behind Ignorance for Mirror) says it keeps the "modified protocol"; its header flag is also bit 14 and it uses `enet_crc64`; last push 2023-11-01 [sg-encs] [sg-enet-h]. Ignorance itself is a Mirror-only transport, last release v1.4.0r2 (2022-04-21), and says it was not designed for use outside Mirror [ignorance]. `ENet-CSharp-FigNet` 2.6.1 also derives from ENet-CSharp and is not checked further [fignet].
- **Thin P/Invoke wrapper over stock lsalzman/enet** is the only way to get a stock-compatible C# side. No maintained one found. Checked: `pilgarlicx/enetcs` (last push 2015-02-25, BSD-2-Clause), `moien007/ENet.Managed` (last push 2021-05-14, MIT, binaries from a fork, no iOS or Android), `sebastian-heinz/Arrowgene.ENet` (pure C#, last push 2020-03-05, MIT, partial port, no tests) [enetcs] [enet-managed] [arrowgene]. Writing our own: about 25 functions plus the `ENetEvent`, `ENetPacket` and `ENetAddress` layouts; a native `libenet` built per platform (iOS as a static library with `__Internal`, as ENet-CSharp does). Estimate: 2 to 4 days plus per-platform native build setup. It must expose `enet_peer_timeout` and `enet_peer_ping_interval` for Review Focus 5.
- **Rust side:** `rusty_enet` 0.4.x is a transpile of ENet 1.3.18 (commit 2662c0d). Its README says: "The entire API has been wrapped in safe Rust bindings, and I've tested things pretty thoroughly in my own projects. Despite the low semver version, this project couldn't be much further from \"ready for serious use\"." That last sentence is ambiguous, and the sentences around it point to the author meaning that the crate is close to ready. The plan's note "calls itself not ready for serious use" is therefore not supported, and this file does not count it against ENet. No issue or crates.io description settles it [rusty-readme]. The `enet` crate (high-level, alpha, 2022) sits on `enet-sys`, which builds the vendored lsalzman/enet C source [enet-rs] [enet-sys-mod].
- **Conclusion:** no pair of maintained libraries is proven wire-compatible. The only candidate pair is `rusty_enet` or `enet-sys` with a C# binding we write over stock ENet.

[sg-enet-h]: https://github.com/SoftwareGuy/ENet-CSharp/blob/master/Source/Native/enet.h
[encs-enet-h]: https://github.com/nxrighthere/ENet-CSharp/blob/2.5.3/Source/Native/enet.h
[ignorance]: https://github.com/SoftwareGuy/Ignorance
[fignet]: https://www.nuget.org/packages/ENet-CSharp-FigNet
[enetcs]: https://github.com/pilgarlicx/enetcs
[enet-managed]: https://github.com/moien007/ENet.Managed
[arrowgene]: https://github.com/sebastian-heinz/Arrowgene.ENet

### Custom layer

Fallback if no library pair passes. Not researched as a library. What we would write, in both Rust and C#:

- Datagram header: type, channel, sequence, ack and ack bitfield.
- Reliable ordered channel: sequence numbers, acks, RTT estimate and resend timer, duplicate drop, reorder buffer.
- Unreliable sequenced channel: sequence compare with wrap-around, drop of older packets (Review Focus 3).
- Connect handshake and a minimal anti-spoof cookie (real tokens are out of B1).
- Keepalive, timeout at 5 s or less, explicit disconnect.
- No fragmentation: every message stays under the 1,200 B datagram, with a hard check.
- Byte-level fixture tests that both languages must pass, plus the lossy-relay test.

Estimate (mine, no source): 4 to 8 person-days for both languages with tests; the long tail is resend and timeout bugs under 5 % loss. We own every bug.

## Serialization candidates

| Criterion | Protobuf (`prost` + Google.Protobuf) | FlatBuffers (official generator both sides) |
|---|---|---|
| Rust: release, maintenance, license | `prost` 0.14.6 (2026-11-12); 0.14.5 (2026-11-10), 0.14.4 (2026-06-07); README badge "passively-maintained"; last commit 2026-11-12. Apache-2.0 [prost-crate] [prost-readme] | `flatbuffers` crate 25.12.19 (2025-12-19). Repo commit 2026-11-06, GitHub release 2026-02-06. Apache-2.0 [fb-crate] [fb-rust-toml] [fb-repo] |
| C#: release, maintenance, license | Google.Protobuf 3.36.2 (2026-09-17); 3.37.0-rc3 (2026-11-13); repo commit 2026-12-09. BSD-3-Clause [pb-nuget] [pb-csproj] [pb-releases] | Google.FlatBuffers on NuGet 25.2.10 (2025-02-11), behind the 25.12.19 tag; the source at the tag has `PackageVersion` 25.12.19. Apache-2.0 [fb-nuget] [fb-cs-csproj] |
| Unity status | Targets `netstandard2.0` and `net8.0` (README text still lists older targets). Not netstandard2.1 itself; 2.0 is a subset of 2.1 (derived). Depends on `System.Memory` and `System.Runtime.CompilerServices.Unsafe`, so those DLLs must ship with it (derived from the csproj). No Reflection.Emit: `ReflectionUtil.cs` has an AOT helper using `MethodInfo.Invoke`, and no `Emit` call; I did not grep the whole tree. `IsTrimmable` is true. IL2CPP stripping: Unity says its linker cannot always detect reflection use, and `link.xml` with `preserve="all"` or `[Preserve]` keeps code (the page does not mention IL2CPP) [unity-strip]; a Unity tracker entry reports a Google.Protobuf IL2CPP iOS failure fixed by preserving the assembly, but I could not open that page (it is gone), so this is unverified [unity-tracker]. No official Unity support statement: not found (searched README and csproj) [pb-csproj] [pb-cs-readme] [pb-reflutil] | `Google.FlatBuffers.csproj` targets `netstandard2.0`, `netstandard2.1`, `net6.0`, `net8.0`. Support table lists "Engine: Unity: Yes" for C# (the table is old; it still says no Rust verifier). Optional `UNSAFE_BYTEBUFFER` and `ENABLE_SPAN_T` defines. No reflection needed at runtime (generated accessors). IL2CPP: not found as a statement; to test in Task 2 [fb-cs-csproj] [fb-support] [fb-cs-bytebuffer] |
| Wire compatibility | Conformance runner is wired into both: `prost` runs it in CI with a failure list; C# has `failure_list_csharp.txt`. Known gap: `prost` does not preserve unknown fields (2 conformance cases fail); C# keeps unknown fields unless told to discard. Not relevant to the spike messages, but a version-skew difference [prost-conf] [pb-conf-cs] [pb-unknown]. Defaults: proto3 scalars at default are not written; both read a missing field as default [prost-readme] | Rust tests read the shared `monsterdata_test.mon` and a Java-written wire file; the C# tests write their own `monsterdata_cstest.mon`. A test that reads a C#-written buffer in Rust or the reverse: not found (searched `tests/`) [fb-rust-tests] [fb-cs-tests]. Fields equal to their default are not stored, so absent and zero are the same for scalars unless `= null` is used [fb-schema] |
| Schema support for the spike messages | `oneof` for `Command`: yes, Rust `enum` in `Option`, C# case property [prost-readme]. Optional nested `target`: a message field is `Option<T>` in Rust, null in C#; `optional` also works [prost-readme]. `i64` and `u64`: `int64`/`sint64`/`sfixed64` and `uint64`/`fixed64` map to `i64`/`u64` and `long`/`ulong` [prost-readme]. Choose `sfixed64` for `x_raw`/`y_raw` so the size is fixed at 8 B (derived from the encoding; a varint `int64` of a negative value takes 10 B) | `union Command { MoveTo, Stop }`: members must be tables, so `Stop` is an empty table. The docs say a vector of unions is "experimental support only in C++" (so `[Command]` needs a wrapper table with one union field; to confirm in Task 2). Optional nested `target`: a table field is nullable. `long` / `ulong` supported [fb-schema] |
| Code generation toolchain | `protoc` (v36.2 matches Google.Protobuf 3.36.2). Rust: `prost-build` in `build.rs` needs `protoc` on the machine. C#: `protoc --csharp_out`. Both run from the same `.proto`. Install: `protoc` only [prost-readme] [pb-cs-readme] [pb-csproj] | `flatc` 25.12.19 for both: `--rust`, `--csharp`. Runtime versions should match the generator. The C# NuGet lags, so use the tag source, or NuGet 25.2.10 with a flatc of that era [fb-releases] [fb-nuget] |
| C# runtime allocations | Not documented (searched csharp README and csproj). Generated message classes are heap objects | Zero-copy reads from a `ByteBuffer`; `FlatBufferBuilder` allocates its buffer (csproj description: "memory efficient", "zero copy") [fb-cs-csproj]. Not benchmarked here |

[prost-crate]: https://crates.io/api/v1/crates/prost
[prost-readme]: https://github.com/tokio-rs/prost/blob/v0.14.6/README.md
[prost-conf]: https://github.com/tokio-rs/prost/blob/v0.14.6/conformance/failing_tests.txt
[pb-nuget]: https://www.nuget.org/packages/Google.Protobuf
[pb-csproj]: https://github.com/protocolbuffers/protobuf/blob/v36.2/csharp/src/Google.Protobuf/Google.Protobuf.csproj
[pb-releases]: https://github.com/protocolbuffers/protobuf/releases
[pb-cs-readme]: https://github.com/protocolbuffers/protobuf/blob/v36.2/csharp/README.md
[pb-reflutil]: https://github.com/protocolbuffers/protobuf/blob/v36.2/csharp/src/Google.Protobuf/Reflection/ReflectionUtil.cs
[pb-conf-cs]: https://github.com/protocolbuffers/protobuf/blob/v36.2/conformance/failure_list_csharp.txt
[pb-unknown]: https://github.com/protocolbuffers/protobuf/blob/v36.2/csharp/src/Google.Protobuf/UnknownFieldSet.cs
[unity-strip]: https://docs.unity3d.com/2022.3/Documentation/Manual/ManagedCodeStripping.html
[unity-tracker]: https://issuetracker.unity3d.com/issues/ios-il2cpp-descriptorvalidationexception-is-thrown-when-using-the-c-number-protobuf-library-and-compiling-the-code
[fb-crate]: https://crates.io/api/v1/crates/flatbuffers
[fb-rust-toml]: https://github.com/google/flatbuffers/blob/v25.12.19/rust/flatbuffers/Cargo.toml
[fb-repo]: https://github.com/google/flatbuffers
[fb-releases]: https://github.com/google/flatbuffers/releases
[fb-nuget]: https://www.nuget.org/packages/Google.FlatBuffers
[fb-cs-csproj]: https://github.com/google/flatbuffers/blob/v25.12.19/net/FlatBuffers/Google.FlatBuffers.csproj
[fb-support]: https://github.com/google/flatbuffers/blob/v25.12.19/docs/source/support.md
[fb-cs-bytebuffer]: https://github.com/google/flatbuffers/blob/v25.12.19/net/FlatBuffers/ByteBuffer.cs
[fb-rust-tests]: https://github.com/google/flatbuffers/blob/v25.12.19/tests/rust_usage_test/tests/integration_test.rs
[fb-cs-tests]: https://github.com/google/flatbuffers/blob/v25.12.19/tests/FlatBuffers.Test/FlatBuffersExampleTests.cs
[fb-schema]: https://github.com/google/flatbuffers/blob/v25.12.19/docs/source/schema.md

## Ranking and prototype order

Hard requirements: (a) a maintained C# implementation usable in Unity (netstandard2.1, IL2CPP, no Reflection.Emit); (b) the same wire format on both sides, proven at byte level, no "almost compatible" port; (c) for serialization, one neutral schema generating both languages; (d) MIT, BSD, Apache-2.0 or zlib license. "Maintained" is judged as: activity in the last 12 months and issues answered.

### Transport

| Candidate | Verdict | Reason |
|---|---|---|
| ENet-CSharp (nxrighthere) and its forks, with `rusty_enet` | Excluded, fails (b) | Different protocol from stock ENet (header flag bit, 64-bit checksum, MTU and ping defaults) [encs-enet-h] [enet-h] |
| `kcp2k-rust` as the Rust side of kcp2k | Excluded, fails (b) | Not the same framing as kcp2k; no tests; single author [kcp2k-rust-common] |
| kcp2k (C#) | Fails (a) as written | No kcp2k commit since 2024-10-12; PR #68 and issue #67 unanswered. Mitigation, not a pass: MIT, small pure C#, no native plugin, stable at V1.41 for 2 years, shipped by active Mirror |
| ENet stock plus our own C# P/Invoke binding | Fails (a) as written, on the C# side | The native C library is maintained (commit 2026-06-23); no maintained C# wrapper of stock ENet exists, so we would own the binding and a native build per platform |
| Custom layer | Fallback, not ranked | We own both sides; license and maintenance N/A |

**Outcome: no transport candidate passes (a) as written.** The team decides before Task 3 between two options (decided: Amir chose our own UDP layer on 2026-12-09, see the [Decision](#decision)):

- **Option A:** accept a vendored, frozen kcp2k that we maintain ourselves.
- **Option B:** write our own C# binding over the maintained stock ENet C library.

If neither is accepted, the custom layer is the only remaining transport. The order below is conditional on the team accepting Option A or Option B. It ranks the two by risk to the spike (how much we write for byte-level compatibility, maturity, fit to our channels and timeouts); it does not say they pass.

1. **Option A: KCP via a vendored kcp2k, with the Rust framing written by us.** About 400 to 600 lines of Rust; the C# side is existing pure managed code, so IL2CPP and mobile are not a binding problem. Its gaps are small: unreliable is not sequenced (we check `tick` in `Snapshot`, which any transport needs anyway) and the 1,194 B unreliable limit at MTU 1200. The maintenance cost moves to us.
2. **Option B: ENet, stock `rusty_enet` or `enet-sys` with our own C# P/Invoke wrapper.** Best channel fit (sequenced unreliable and configurable timeouts built in, so Review Focus 3 and 5 come free) and stock-compatible by construction. Costs: a C# binding we write, and a native library per platform including iOS static linking.
3. **Custom layer.** Fallback if neither option is accepted or both fail their prototype; 4 to 8 person-days (estimate).

Prototype order for the transport (conditional on the team accepting Option A or Option B):

- **First: Option A, KCP (vendored kcp2k + Rust framing).** Pure managed C#, the framing is fully documented above, and only the Rust side is new code.
- **Fallback: Option B, ENet with our own binding over stock ENet 1.3.18.** If kcp2k's Rust framing cannot be made byte-exact, or Option A is rejected, the stock C library gives a proven protocol on both ends. After that, the custom layer.

### Serialization

| Candidate | Verdict | Reason |
|---|---|---|
| Protobuf (`prost` 0.14.6 + Google.Protobuf 3.36.2) | Passes (a) to (d), except that the IL2CPP part of (a) was not checked (see [Risks left open](#risks-left-open)) | Both active within the last 3 months (`prost` is flagged "passively-maintained"); BSD-3-Clause and Apache-2.0; one `.proto`, one `protoc`. Open risk: IL2CPP stripping needs `link.xml` or `[Preserve]` (source unverified); Task 2 must build for IL2CPP or say it could not |
| FlatBuffers (`flatbuffers` 25.12.19 + C# at the same tag) | Passes (a) to (d) | Maintained; Apache-2.0; no reflection. Costs: NuGet package lags the generator (use source), vector of unions needs a wrapper table, no cross-language byte test found |

Ranking by risk: Protobuf first. The messages map directly (`oneof` inside `repeated`, optional message, 64-bit ints), the toolchain is one tool, and the only known Unity issue has a known workaround. FlatBuffers has the lower runtime cost but more schema work and a version skew between runtime and generator.

Prototype order for serialization:

- **First: Protobuf (`prost` + Google.Protobuf).** It fits the schema without workarounds; the checks are `sfixed64` sizing and IL2CPP stripping.
- **Fallback: FlatBuffers.** If Protobuf fails inside Task 2 (for example IL2CPP), switch once, using a wrapper table around the `Command` union.

## Task 2: serialization interop

### What was proven

- The schema from `TRANSPORT.md` ("Schema sketch", with `client_nonce = 8`) is in `schema/spike.proto`. Rust types come from `prost-build`, C# types from `protoc`.
- 14 fixtures (6 messages in several shapes, both datagrams with every field set, the 23-byte challenge reply, and a `hello` and a `welcome` datagram padded to exactly 1,200 bytes) are written by each language. The edge values include `i64::MIN` and `i64::MAX` coordinates, an empty command list, 10-champion snapshots with and without targets, `u64::MAX` and `u32::MAX` counters, and a non-ASCII name.
- C# decodes every Rust fixture to the same values, and Rust decodes every C# fixture to the same values (`DecodesRustFixtures`, `decodes_csharp_fixtures`).
- Review Focus 1 holds at message level. Review Focus 4 holds at decode level: no input made the decoder panic.

### Re-encoding (Step 4)

Re-encoding gave identical bytes on both sides: every C# fixture equals the Rust fixture of the same name, byte for byte, and decoding then re-encoding changes nothing, in both languages. Both tests assert it. Identical bytes were not required; they hold for this schema because both encoders write fields in field-number order.

### Truncated and garbage input (Step 5)

- Every strict prefix of every fixture either failed to decode or decoded to a different value than the full message.
- Of 1,000 seeded random byte strings (length 0 to 1,200), 2 decoded without error as a `ClientDatagram` and 2 as a `ServerDatagram` (the rest failed). None caused a panic.
- A datagram with 100,000 nested unknown start-group tags, closed or not, caused no panic and no stack overflow.

### Sizes (Step 6)

Encoded sizes in bytes, measured by `snapshot_fits_one_datagram` with the assumptions of `TRANSPORT.md` ("Largest": every field at the most the caps allow; "Typical": the assumptions above "Bytes per field"). The `Snapshot` inside the envelope is the message plus 3 bytes (tag and 2-byte length).

| Item | Measured largest | `TRANSPORT.md` largest | Measured typical | `TRANSPORT.md` typical |
|---|---|---|---|---|
| 10-champion `Snapshot` message, with targets | 501 | | 444 | |
| 10-champion `Snapshot` inside the envelope, with targets | 504 | 504 | 447 | 447 |
| 10-champion `Snapshot` inside the envelope, without targets | | | 247 | 247 |
| Server datagram during play, with targets | 539 | 539 | 464 | 464 |
| Server datagram during play, without targets | | | 264 | 264 |
| Client datagram during play | 1,180 (38 one-command inputs) | 1,200 by the window rule | 126 (4 unacked inputs) | 126 |
| Challenge reply | 23 | 23 | 23 | 23 |

No measured figure is larger than `TRANSPORT.md`'s. The largest server datagram is 539 B, 45 % of the limit, and the test asserts it stays at or under 1,200 B. The largest client datagram with 38 one-command inputs is 1,180 B, also under the limit. The padded `hello` and `welcome` datagrams are exactly 1,200 B.

### Versions and toolchain

- `prost` and `prost-build` 0.14.6 (exact), `protoc` 29.3, Google.Protobuf 3.36.2, .NET SDK 11.0.101 (projects target `net11.0`), xUnit 2.9.3.
- C# generated by `protoc` 29.3 builds and runs against Google.Protobuf 3.36.2 without warnings, so the fallback to 3.29.3 was not needed.
- `NetSpike.csproj` sets `LangVersion` 9.0, the C# level Unity supports.

### IL2CPP

No IL2CPP build was made: Unity is outside this task and nothing goes into `client/`. The stripping risk of the Task 1 verdict (`link.xml` or `[Preserve]`) stays open for B2.

### State at the end of the task

Serialization interop is proven in both directions, byte for byte, with Protobuf. The fallback to FlatBuffers is not needed. Open for later: IL2CPP stripping (B2). Tasks 3, 3b and 4 build on `net-spike` (Rust types) and `NetSpike` (C# types).

## Task 3: server side of the transport

### What was built

`net-spike` now holds `Server` (`rust/src/server.rs`), with the public constants (`PROTOCOL_ID` 0xC0FF_EE01, `PROTOCOL_VERSION` 1, `TICK_RATE` 30, `MAX_DATAGRAM` 1,200 and the caps) in `rust/src/lib.rs`, and a thin `server` binary (`rust/src/bin/server.rs`).

- Handshake: stateless SipHash-2-4 cookie (random 128-bit secret, rotated every 120 s, previous secret valid one more period, both replaced after a jump of two periods or more), 23 B challenge reply, pending slot with one padded `welcome` per tick in which a `hello` arrived, confirmation by the first datagram without `hello`. 10 slots.
- Receive checks in the order of `TRANSPORT.md` (size, decode, `protocol_id`, address and cookie, caps), each drop counted per reason and never answered. Inputs apply as the run starting at `last_applied + 1`; duplicates are counted.
- Each tick: drain the socket (64 KiB buffer; 64 receive errors in a row end the drain for that tick), expire slots after 5 s, move the 10 simulated champions one step towards their targets, send `welcome` or snapshot datagrams. `close` sends 5 disconnect datagrams to every slot.
- The server binary schedules ticks from one `Instant`, and prints the `SUMMARY` line after Ctrl-C.

### Tests

`rust/tests/server.rs`: the 21 tests of the plan, driven by raw UDP sockets and a `now` passed to `tick`, with no sleeping for protocol durations. On macOS loopback delivery is asynchronous, so each test ticks until the report's `datagrams_read` catches up (bounded to 2 s). `cargo test` passes (21 server tests, 4 codec tests), stable over 9 runs, in about 0.1 s.

### Receive buffer obtained

1,048,576 bytes on this machine (macOS), as requested.

### Dependencies

| Crate | Version | License |
|---|---|---|
| `siphasher` | =1.0.4 | MIT OR Apache-2.0 |
| `getrandom` | =0.4.4 | MIT OR Apache-2.0 |
| `socket2` | =0.6.5 | MIT OR Apache-2.0 |
| `ctrlc` | =3.5.4 | MIT OR Apache-2.0 |

What they pull in (`libc`, `cfg-if`, `bitflags`, `nix`, `objc2`, `block2`, `dispatch2`, `cfg_aliases`, `r-efi`, `windows-sys`, `rustix`, `linux-raw-sys`) is MIT, Apache-2.0, Zlib or dual with one of them. `r-efi` also offers LGPL-2.1-or-later as an alternative; MIT is chosen, and it only builds for UEFI targets.

### Deviations and limits

- `in_order` is computed when an input is applied. It stays true under the current apply rule and would catch a change to that rule.
- The server sends the first snapshot in the same tick that confirms the slot, not one tick later: this removes a wait and breaks no rule.
- A `hello` is also required to be exactly 1,200 B from a known slot's address (it counts under the cookie reason), so that a `welcome` is never larger than the `hello` that causes it.
- `oversized_fields_are_dropped` covers the server's fields (name, commands, inputs per datagram, `client_seq` 0, `protocol_version`). The `Champion` with `owner` 256 is a client-side check (Tasks 3b and 4).
- A `hello` with cookie 0 gets its challenge reply before the caps are checked (the order in `TRANSPORT.md`), so an oversized name still gets a 23 B reply.

## Task 3b: client, relay and loss tests

### What was built

- `Client` (`rust/src/client.rs`): the client side of the transport, with the receive checks in the order of `TRANSPORT.md`, one datagram per tick carrying every unacked input, and the newest snapshot applied at once. It disconnects when a 39th input would be due while 38 are unacked (the server's cap per datagram). A datagram above 1,200 B is refused and counted; the count stays 0 in the tests.
- `Relay` (`rust/src/relay.rs`): one UDP socket, 25 ms delay plus 0 to 50 ms jitter, 5 % loss, a seeded xorshift64 per direction, two draws per datagram. It is the test network, not the product.
- `client` and `relay` binaries (thin wrappers) and `rust/tests/transport.rs`: 10 tests. Three run in real time through the relay (`reliable_inputs_survive_loss`, `stale_snapshots_are_ignored`, `silent_peer_times_out`); the others use a raw socket in place of the server and move time through `now`.
- Evidence for Review Focus 2 is not the server's `in_order` (true by construction). It is: the server applied 300 inputs, the client created 300, its highest ack is 300, and the relay dropped datagrams in both directions.

### Manual run (release binaries, defaults, seed 1, client with 300 inputs)

```
client: connect time: 403.3 ms
client: bytes per second, whole run: sent 4540, received 13038 (UDP payload)
client: connect phase: 10041 B in 13 datagrams sent, 5356 B in 9 datagrams received
client: steady state (10.0 s from the first applied snapshot), bytes per second:
client:   up: payload 3719, with headers 4570
client:   down: payload 13027, with headers 13820
relay: to server: forwarded=296 dropped=21 bytes=44640
relay: to client: forwarded=296 dropped=16 bytes=137509
SUMMARY role=server inputs=300 in_order=true duplicates=836 malformed_dropped=4 snapshots_sent=304
SUMMARY role=relay forwarded=592 dropped=37 bytes=182149
SUMMARY role=client inputs_sent=300 snapshots_received=284 snapshots_applied=270 stale_dropped=14 rtt_ms_avg=124
```

The 4 malformed datagrams are the extra copies of the client's 5 disconnect datagrams: the first frees the slot, the other 4 come from an address without a slot. The relay dropped 21 of 317 datagrams towards the server and 16 of 312 towards the client (6.6 % and 5.1 %).

### Measurements

- Round trip: 124 ms mean over the `pong` samples. The relay alone gives about 100 ms; a sample also includes up to one server tick and one client tick of waiting (up to 67 ms).
- Snapshot delivery: the server sent 304 snapshots; the client received 284 (93.4 %) and applied 270 (88.8 %). 14 arrived out of order and were dropped as stale (`applied + stale = received`). The test requires at least 80 % applied.
- Bandwidth in steady state, counted from the first applied snapshot for 10.0 s, with 28 B of IPv4 and UDP headers per datagram. TRANSPORT.md's figures are steady-state figures (a 464 B snapshot datagram with targets, 4 unacked one-command inputs per client datagram):

  | Direction | Payload | With headers | TRANSPORT.md (derived) |
  |---|---|---|---|
  | Server to client (received) | 13.0 KB/s | 13.8 KB/s | 14.8 KB/s |
  | Client to server (sent) | 3.7 KB/s | 4.6 KB/s | 4.6 KB/s |

  Up matches the derived figure exactly: about 30 datagrams per second at about 124 B of payload each, close to the 126 B of the derived typical case. Down is 7 % below: the 5 % loss removes that share of the snapshots; the remaining gap is not explained (estimate, not measured). The spike server always sends targets, so its snapshot datagrams are the typical size (137.5 KB over 296 relayed datagrams, about 465 B each).
- Connect phase, on its own (before the first applied snapshot): the client sent 10.0 KB in 13 datagrams, mostly padded 1,200 B `hello` datagrams, one per tick until the `welcome` was read; it received 5.4 KB in 9 datagrams (23 B challenge replies, the 1,200 B `welcome` datagrams and the first snapshot). Over the whole 10.4 s run these add about 1 KB/s up and 0.5 KB/s down, which is why the whole-run averages (4.5 KB/s up, 13.0 KB/s down) differ from the steady-state ones. This cost is paid once per connection.
- Connect time, first `hello` to first applied snapshot: 403.3 ms. `TRANSPORT.md` says about three round trips; at 100 to 140 ms each that is 300 to 420 ms, which matches.
- Test suite wall time: about 10.7 s (the 10 transport tests take 10.4 s, the three real-time ones run in parallel at about 10 s; the 21 server tests take 0.2 s). Five full runs passed.

### Deviations and notes

- None from the rulings. No server change was needed.
- The relay seeds its generators through one splitmix64 step: plain xorshift64 of seed 1 starts with tiny outputs, and the first datagrams would all be lost.
- A challenge reply that arrives after the cookie was adopted is ignored without restarting the 5 s timer.

## Task 4: C# client against the Rust server

### What was built

- `ClientSession` (`csharp/NetSpike/ClientSession.cs`): the client's session logic with no socket. Same behaviour and counters as the Rust `Client`: receive checks in the order of `TRANSPORT.md`, one datagram per tick with every unacked input, the newest snapshot applied at once, the same four disconnect reasons. Tests feed it bytes and a `TimeSpan`.
- `Client` (`csharp/NetSpike/Client.cs`): the non-blocking `Socket` around it. It polls before each read (no exception per empty read), reads into a 64 KiB buffer, and counts socket errors without letting them escape the tick.
- `Program.cs`: thin host, 30 Hz from a `Stopwatch`, flags `--server`, `--inputs`, `--silent-after`. It prints the Rust client's lines plus two C#-only lines (last applied tick ever decreased, allocated bytes per tick).
- `csharp/NetSpike.Unity/NetSpike.Unity.csproj`: build-only `netstandard2.1` library, C# 9, that links the generated types, `ClientSession.cs` and `Client.cs`. Nothing references it.
- `ClientTests.cs`: 11 xUnit tests, no network: the brief's eight cases plus the three caps cases (`owner` 256, 11 champions, `player_id` 256). Each checks that the right counter went up by one, that state, cookie and last applied tick did not change, and that the next valid datagram is accepted. With the two codec tests, `dotnet test` runs 13 tests, all passing.
- `dotnet build csharp/NetSpike.Unity/NetSpike.Unity.csproj`: succeeded, 0 warnings, 0 errors (`netstandard2.1`, `TreatWarningsAsErrors`).

### Run A (release binaries, defaults, seed 1, 300 inputs, through the relay)

```
client: client on 127.0.0.1:51773
client: connect time: 407.4 ms
client: end state: Connected
client: bytes per second: sent 4527, received 13042 (UDP payload)
client: connect phase: 10041 B in 13 datagrams sent, 5356 B in 9 datagrams received
client: steady state (10.0 s from the first applied snapshot), bytes per second:
client:   up: payload 3713, with headers 4565
client:   down: payload 13047, with headers 13840
client: last applied tick ever decreased: no
client: allocated bytes per tick (steady state, 300 ticks): 2156
relay: to server: forwarded=297 dropped=21 bytes=44653
relay: to client: forwarded=297 dropped=16 bytes=137957
SUMMARY role=server inputs=300 in_order=true duplicates=836 malformed_dropped=4 snapshots_sent=305
SUMMARY role=relay forwarded=594 dropped=37 bytes=182610
SUMMARY role=client inputs_sent=300 snapshots_received=285 snapshots_applied=268 stale_dropped=17 rtt_ms_avg=137
```

The client exited 0. Acceptance checks:

| Check | Result |
|---|---|
| Server `inputs=300` | 300 |
| Client exit 0, all 300 inputs acked | exit 0, 300 created, acked |
| Relay dropped in both directions | 21 to the server, 16 to the client |
| `snapshots_applied` at least 80 % of the server's `snapshots_sent` | 268 of 305 = 87.9 % |
| `stale_dropped` at least 1 | 17 |
| `applied + stale == received` | 268 + 17 = 285 |
| Last applied tick never decreased | no decrease |

### Run B (`--silent-after 3`, a silent peer both ways)

Client: `client --server 127.0.0.1:7778 --inputs 300 --silent-after 3`. The server log was timestamped with the wall clock to compare the two processes.

```
client: silent: last send at 3.304 s (epoch 1796937934.829)
client: silent: last datagram read at 8.406 s (epoch 1796937939.931)
client: silent: timeout at 13.467 s (epoch 1796937944.993), 5.062 s after the last datagram read
client: end state: Disconnected(Timeout)   (exit 0)
server: [   9.539s] slot freed: timeout    (epoch 1796937939.889)
SUMMARY role=server inputs=91 in_order=true duplicates=248 malformed_dropped=0 snapshots_sent=241
SUMMARY role=client inputs_sent=92 snapshots_received=229 snapshots_applied=217 stale_dropped=12 rtt_ms_avg=150
```

- Server side: the client's last send to the server's "slot freed: timeout" was 5.060 s (limit 4.5 to 5.3 s). Pass.
- Client side: the client's own timeout came 5.062 s after the last datagram it read (limit 5.2 s). Pass. The client kept reading until the server freed the slot, then timed out on its own, without `close`. This is the C# timeout path of a connected client, which no Rust test reaches.
- The server applied 91 inputs and the client created 92. Cause (derived): the only datagram carrying input 92 was lost (the relay dropped 5 datagrams toward the server in run B; that count is in the controller's ledger, not in this file), and the silent client never repeated it.

### Differences with the Rust client (Task 3b run, same defaults and seed)

| | Rust (3b) | C# (run A) |
|---|---|---|
| Round trip, mean | 124 ms | 137 ms |
| Snapshots received / applied (server sent) | 284 / 270 (304) | 285 / 268 (305) |
| Stale dropped | 14 | 17 |
| Connect time | 403.3 ms | 407.4 ms |
| Up, payload / with headers | 3.7 / 4.6 KB/s | 3.7 / 4.6 KB/s |
| Down, payload / with headers | 13.0 / 13.8 KB/s | 13.0 / 13.8 KB/s |
| Allocations per tick, steady state | not measured | 2,156 B |

- The round trip differs by 13 ms, within the variation of one run: a sample includes up to one tick on each side, and the two runs interleave ticks and relay jitter differently. The relay's seed fixes the loss pattern per position, not the timing. Nothing points to a C# cost; one run each is a weak basis, so no stronger claim is made.
- Allocations: about 2.2 KB per tick from the first applied snapshot (the client's `ClientDatagram` and its inputs, the encoded byte array, the parsed `ServerDatagram` with its snapshot and champions). That is about 65 KB/s; nothing was optimised.
- The 1,200 B `welcome` check: the C# client drops a `welcome` datagram shorter than 1,200 B, counted under size, with nothing in it applied. The Rust client has no such check and accepts a short `welcome`. The Rust client was not changed.

### Deviations and notes

- None from the rulings.
- The binary sets the culture to invariant so its numbers print with dots on a machine with a French locale.
- `--silent-after` ignores the "all inputs acked" end condition, so that only the timeout ends the run.
