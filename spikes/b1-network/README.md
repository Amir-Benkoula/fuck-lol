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

## Run the tests

```sh
(cd rust && cargo test)
dotnet test csharp/NetSpike.Tests/NetSpike.Tests.csproj
```

`writes_fixtures` and `WritesFixtures` rewrite the fixtures with the same bytes, so `git status` stays clean. To see the random-string and size figures, run `cargo test -- --nocapture`.
