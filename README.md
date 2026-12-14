# Fuck LoL

5v5 MOBA in 3D: three lanes, a jungle between the lanes, creeps and objectives. Inspired by League of Legends, with its own mechanics. The project's top priority is a **flawless server** (authoritative, replayable, tested).

*Fuck LoL is a working title.*

## Status

The monorepo is initialized. The server has its first crate, `sim-core`: deterministic movement, pathfinding around walls, champion collision, state checksum and replays.

| Exists today | Planned, not created yet |
|---|---|
| Unity project in `client/` | Server Rust crates (see below) |
| `sim-core` crate in `server/` | Message definitions in `protocol/` |
| `protocol/`, `infra/` folders (empty), first map in `content/map/` | Game data in `content/` |
| | Docker |
| CI for `server/` (GitHub Actions) | |

Tasks are tracked in Notion, project "Fuck LoL - Gestion de projet", Tasks tab. Remaining server work for M0 is described in [docs/server-roadmap.md](docs/server-roadmap.md).

## Principles to follow

These rules shape the whole project. Breaking them breaks replays, security or determinism.

1. **The server is the referee.** The client sends *intents* ("move to X", "cast spell 2 on target Y"), never state. The server validates everything: range, cooldown, mana, collisions.
2. **Fog of war is enforced by the server.** It does not send entities a team cannot see. This is the only defense against maphacks.
3. **`sim-core` is pure and deterministic.** The same inputs always produce the same result, on any machine. So: no I/O, no system clock, **no floats** (fixed-point math), a PRNG seeded per match, no iteration over a `HashMap` (use `IndexMap` or `BTreeMap`), a single thread, a fixed 30 Hz tick.
4. **One source of truth per topic.** Network messages are defined in `protocol/`. Game values (stats, spells, cooldowns) live in `content/`. Never put them only in Unity: the server cannot read them.
5. **The client decides nothing important.** It renders, captures input, interpolates positions and predicts the player's movement to keep the game responsive. The server corrects it.
6. **One match = one server process.** A crash does not affect other matches.
7. **Never edit generated files by hand.** Change the source (`protocol/`) and regenerate.

## Stack

| Item | Choice |
|---|---|
| Client | Unity 6000.6.11f1, C#, URP 17.6 rendering, Input System 1.20.1 |
| Server | Rust, Cargo workspace (resolver 3) |
| Network | Our own UDP layer in Rust and C#, with its packet envelope in the Protobuf schema. Fallback: KCP, with inputs on its unreliable channel ([B1 decision](spikes/b1-network/FINDINGS.md#decision)) |
| Message serialization | Protobuf, also for replay files: `prost` 0.14.6 in Rust, Google.Protobuf 3.36.2 in C# ([B1 decision](spikes/b1-network/FINDINGS.md#decision)) |
| Data | PostgreSQL and Redis, later |
| Deployment | Docker, then Kubernetes and Agones, later |
| Project management | Notion |

Architecture decisions are recorded in the Notion page "Décisions d'architecture (ADR)". The Rust, Unity and fixed-tick choices are still "Proposée" (proposed) there. Client-side prediction is "À trancher" (to be decided). Network transport and message serialization are decided (ADR-005): see the [B1 decision](spikes/b1-network/FINDINGS.md#decision).

## Repository structure

```
fuck-lol/
  client/     Unity project (rendering, input, UI)
  server/     Cargo workspace (simulation and game server)
  protocol/   client <-> server message definitions
  content/    shared game data
  infra/      Docker, deployment
```

### `client/`

Unity project. Open this folder with Unity Hub. The client receives the server state, renders it and sends the player's intents. It contains no decisive gameplay rule.

### `server/`

Cargo workspace. `sim-core` exists, the other crates are planned:

| Crate | Role |
|---|---|
| `sim-core` | Game rules. Pure, deterministic, no networking |
| `protocol` | Rust types generated from `protocol/` |
| `game-server` | 30 Hz tick loop and networking, hosts `sim-core` |
| `bot-client` | Headless client for load and desync tests |
| `replay-tool` | Replays a match from its seed and inputs |
| `gateway`, `matchmaker` | Services around matches, later |

Dependency rule: `game-server` depends on `sim-core`, never the other way around. To add a crate, create its folder in `server/` and add it to `members` in `server/Cargo.toml`.

### `protocol/`

The messages exchanged over the network, written once in a neutral format. A tool generates the Rust code (in `server/`) and the C# code (in `client/Assets/`).

- Client to server: intents (movement, spell casts).
- Server to client: state snapshots, events, connection.

### `content/`

Game values as text files (RON, TOML or JSON): champions, spells, creeps, jungle camps. The server reads them to compute, the client to display. The walkability grid exported from the Unity scene (plain text, format in `content/map/README.md`) goes in `content/map/`, because the server computes paths.

`content/` is versioned with the server code: a replay must run with the values from the time of the match.

### `infra/`

`Dockerfile`, `docker-compose.yml` (server, PostgreSQL, Redis) and, later, deployment. CI workflows go in `.github/workflows/`, not here.

## Getting started

Prerequisites:

- Unity Hub and editor **6000.6.11f1**.
- Stable Rust via `rustup`. Version 1.91.1 was used. Edition 2024 requires Rust 1.85 or newer.

Client: open `client/` in Unity Hub.

Server:

```bash
cd server
cargo test
```

`cargo test --release` must pass with the same golden checksum.

## Replays and versions

A replay has three parts: the random seed, the list of inputs `(tick, player, command)` and the simulation version. Consequences:

- Every released version of `sim-core` must stay replayable (archive builds per patch).
- The server computes a state checksum every N ticks to detect desyncs.
- A "golden" replay test must run in CI. It fails if a change alters the result.

## Working conventions

- `main` always stays stable. Branch protection must be configured on the host.
- Working branches: `feature/xxx` and `fix/xxx`.
- Every pull request is reviewed by the other developer before merging.
- One PR = one topic, small and tested.
- Short commit messages, in the imperative mood.
- Language of code, commits and branch names: English.

## Git and generated files

- `client/.gitignore` excludes the folders generated by Unity (`Library/`, `Temp/`, `Logs/`, `UserSettings/`, `.csproj` and `.slnx` files). Never commit `Library/`, it weighs several GB.
- Always commit Unity's `.meta` files together with their assets.
- The root `.gitignore` excludes the `._*` and `.DS_Store` files created by macOS.
- Git LFS is not configured yet. Enable it before adding heavy assets (textures, models, audio).

## Documentation

Server roadmap: [docs/server-roadmap.md](docs/server-roadmap.md).

The project workspace lives in Notion, project "Fuck LoL - Gestion de projet", Docs tab. It is written in French. Pages:

- "Vision & game design"
- "Décisions d'architecture (ADR)"
- "Conventions & workflow"
- "Design des champions et des sorts" (champion and spell design)
- "Équilibrage" (balancing)
- "Bugs & désyncs"
- "Glossaire" (glossary: tick, snapshot, desync, navmesh, etc.)
- "Infra & déploiement"
- "Art & assets"
- "Notes de réunion" (meeting notes)

Technical documentation that must evolve with the code (architecture, network protocol) is written in this repository, in Markdown and in English, not in Notion.
