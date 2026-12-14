# Server roadmap (M0)

Draft, 2026-12-02. Client work is paused: both developers work on the server.

## Goal

M0 is done on the server side when a headless bot plays a match over the network against the game server, the match is recorded, and the recording replays to the same checksum in CI.

## Out of scope for M0

- Unity client work (the bot client stands in for it)
- Combat, creeps, towers, fog of war (M1)
- Matchmaking, accounts, databases, Docker, Kubernetes
- Client-side prediction, packet encryption

## Two parallel tracks

| | Track A: simulation | Track B: network |
|---|---|---|
| Crates | `sim-core` | `protocol`, `game-server`, `bot-client`, `replay-tool` |
| Needs from the other track | Nothing | The `Command` and `Replay` types from A1 (from B2 on) |

B1 needs nothing from track A, so both developers can start on day one.

### A1. Simulation foundation

Detailed plan: [`docs/superpowers/plans/2026-12-02-sim-core-foundation.md`](superpowers/plans/2026-12-02-sim-core-foundation.md)

- Fixed-point numbers (Q32.32 in an `i64`, standard library only) and 2D vectors
- Champions moving toward a target at 30 Hz on a bounded map
- Commands validated by the simulation: unknown players ignored, targets clamped to the map
- State checksum (FNV-1a 64) and in-memory replays (config + commands + tick count)
- Golden replay test, determinism guards in clippy, CI

Exit: tests pass in debug and release, on macOS and on Linux in CI, with the same golden checksum.

### A2. Map and pathfinding

- Walkability map loaded from `content/map/`, in a format defined by the server. The Unity export (client work, later) writes this same format.
- A* pathfinding with path smoothing: champions follow paths instead of straight lines.
- Champion-to-champion collision (simple radius).

Decision: a grid of 64-unit cells (256 × 256 for the largest map), not a navmesh. It is simpler, deterministic, and enough for a MOBA.

Detailed plan: [`docs/superpowers/plans/2026-12-05-map-pathfinding-a2.md`](superpowers/plans/2026-12-05-map-pathfinding-a2.md)

Exit: tests pass in debug and release on macOS and Linux, both golden scenarios are pinned, the proving-ground map parses and behaves.

### B1. Network spike (time-boxed: 2 days) (done)

Done on 2026-12-10: Protobuf for network messages and replay files, and our own UDP layer in Rust and in C#, recorded with the evidence in [FINDINGS.md](../spikes/b1-network/FINDINGS.md#decision).

Choose, then record in the ADR page:

- **Serialization** of network messages and replay files. Default candidate: Protobuf (`prost` in Rust, `Google.Protobuf` in C#).
- **UDP transport** with reliable and unreliable channels. Candidates to verify: ENet (`rusty_enet` in Rust, ENet-CSharp in Unity), or a small custom layer.

Rule for both: the same wire format must have a maintained C# implementation that works in Unity, even though the client is paused.

Deliverable: a throwaway Rust prototype that sends a message over the chosen transport and decodes it, plus the ADR entries. This closes ADR-005.

### B2. `protocol`

- Message definitions in `protocol/`, Rust code generated into `server/protocol`.
- Messages: `Hello` / `Welcome` (join with a match token), `Input` (commands), `Snapshot` (full state at first, deltas once minions exist), `Ping` / `Pong`.
- C# generation is set up when client work resumes.

### B3. `game-server`

- One process per match: loads a `MatchConfig`, waits for players, runs the 30 Hz loop. The real clock is allowed here, never in `sim-core`.
- The server stamps each received command with the tick it is applied on. The client never chooses the tick.
- Sends a snapshot every tick, logs the checksum every 30 ticks, records the replay and writes it at the end of the match.

### B4. `bot-client`

- Headless client: joins, sends scripted or random `MoveTo` commands, measures round-trip time.
- Runs 1 to 10 bots against a local server.

### B5. `replay-tool` and recorded replays in CI

- Replay files carry the simulation version, so a replay is always run by the matching `sim-core`.
- `replay-tool verify <file>` re-runs a replay and compares checksums.
- Replays recorded from bot matches are added to CI.

## End of M0 (server)

1. `game-server` runs a 5-minute match with 10 bots on a developer machine.
2. The recorded replay passes `replay-tool verify`.
3. CI runs the golden test and the recorded replays on every pull request.
4. The simulation step stays far below the 33 ms tick budget (target: under 1 ms for 10 champions, measured in `game-server`).

## Sync points between the two developers

1. After A1: B2 messages mirror `Command`.
2. B3 hosts `sim-core`.
3. B5 stores `Replay` with the serialization chosen in B1.

## Decisions to record in the ADR page

- Fixed point: own Q32.32 type in an `i64`, standard library only (A1).
- State checksum: FNV-1a 64 over a fixed byte encoding (A1).
- Serialization and transport (B1, closes ADR-005).
- Map representation: a grid of 64-unit cells, not a navmesh (A2).
- Champion collision: a step that would overlap another champion is blocked, nobody is pushed (A2).
