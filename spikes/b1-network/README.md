# Network spike (B1)

Prototypes for the UDP transport between the Rust server and the Unity C# client. See `FINDINGS.md` for results and `TRANSPORT.md` for the transport checklist.

## Layout

- `schema/spike.proto`: the messages and the two datagram envelopes, defined once.
- `rust/`: Cargo package `net-spike` (not part of the `server/` workspace).
- `csharp/`: `NetSpike` (generated types, client stub) and `NetSpike.Tests` (xUnit).
- `fixtures/rust/` and `fixtures/csharp/`: the same `.bin` files, each encoded by one language and decoded by the other.

## Install the tools

- Rust (stable, tested with 1.91.1) and `protoc` 29.3 on `PATH` (or set `PROTOC`). `prost-build` runs it from `rust/build.rs`.
- .NET SDK 11 (tested with 11.0.101). NuGet restores Google.Protobuf 3.36.2 and xUnit.

## Regenerate the code

- Rust: nothing to do. `cargo build` regenerates the types when `schema/spike.proto` changes.
- C#: the generated file is committed. From `spikes/b1-network`:

  ```sh
  protoc -I schema --csharp_out=csharp/NetSpike/Generated schema/spike.proto
  ```

## Run the server

```sh
(cd rust && cargo run --bin server -- --bind 127.0.0.1:7777)
```

It ticks at 30 Hz, prints the receive buffer it obtained and one line per slot event, and on Ctrl-C closes every slot and prints the `SUMMARY role=server ...` line.

## Run the server, the relay and the client together

Three terminals, from `spikes/b1-network/rust`:

```sh
cargo run --release --bin server -- --bind 127.0.0.1:7777
cargo run --release --bin relay -- --listen 127.0.0.1:7778 --server 127.0.0.1:7777 --seed 1
cargo run --release --bin client -- --server 127.0.0.1:7778 --inputs 300
```

The relay adds 25 ms plus 0 to 50 ms of jitter and loses 5 % of datagrams (`--delay-ms`, `--jitter-ms`, `--loss` as a fraction, `--seed`). The client ends when its inputs are acked (exit code 0), and prints the connect time, the bytes per second and its `SUMMARY role=client ...` line. Stop the relay and the server with Ctrl-C: each prints its `SUMMARY` line only then.

## Run the tests

```sh
(cd rust && cargo test)
dotnet test csharp/NetSpike.Tests/NetSpike.Tests.csproj
```

`writes_fixtures` and `WritesFixtures` rewrite the fixtures with the same bytes, so `git status` stays clean. To see the random-string and size figures, run `cargo test -- --nocapture`.
