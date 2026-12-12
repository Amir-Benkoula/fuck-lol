//! Generated message types and the transport (`Server`, `Client` and the test `Relay`).
include!(concat!(env!("OUT_DIR"), "/netspike.rs"));

mod client;
mod relay;
mod server;
pub use client::{Client, ClientConfig, ClientReport, ClientState, DisconnectReason};
pub use relay::{Relay, RelayConfig, RelayReport};
pub use server::{Server, ServerConfig, ServerReport};

/// First field of every datagram; never 0.
pub const PROTOCOL_ID: u32 = 0xC0FF_EE01;
/// Sent in `Hello`; a server ignores any other value.
pub const PROTOCOL_VERSION: u32 = 1;
pub const TICK_RATE: u32 = 30;
/// Largest UDP payload, in both directions.
pub const MAX_DATAGRAM: usize = 1200;
/// Slots on the server.
pub const MAX_SLOTS: usize = 10;
pub const MAX_NAME_BYTES: usize = 32;
pub const MAX_COMMANDS_PER_INPUT: usize = 4;
pub const MAX_INPUTS_PER_DATAGRAM: usize = 38;
pub const MAX_CHAMPIONS: usize = 10;
/// Seconds without an accepted datagram that end a session.
pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Length of the `padding` field (15) that makes a datagram exactly `MAX_DATAGRAM` bytes, given
/// its encoded length without padding. The field costs a tag byte plus a 2-byte length.
pub fn padding_len(encoded_len_without_padding: usize) -> usize {
    MAX_DATAGRAM - encoded_len_without_padding - 3
}
