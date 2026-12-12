//! Runs the lossy relay until Ctrl-C. Thin wrapper around `net_spike::Relay`.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use net_spike::{Relay, RelayConfig};

fn main() {
    let mut config = RelayConfig::new(([127, 0, 0, 1], 7778).into(), ([127, 0, 0, 1], 7777).into());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args.next().unwrap_or_default();
        match arg.as_str() {
            "--listen" => config.listen = value.parse().expect("--listen needs ip:port"),
            "--server" => config.server = value.parse().expect("--server needs ip:port"),
            "--delay-ms" => config.delay_ms = value.parse().expect("--delay-ms needs a number"),
            "--jitter-ms" => config.jitter_ms = value.parse().expect("--jitter-ms needs a number"),
            "--loss" => config.loss = value.parse().expect("--loss needs a fraction, 0.05 is 5 %"),
            "--seed" => config.seed = value.parse().expect("--seed needs a number"),
            _ => {
                eprintln!("usage: relay [--listen ip:port] [--server ip:port] [--delay-ms n] [--jitter-ms n] [--loss f] [--seed n]");
                std::process::exit(2);
            }
        }
    }
    let mut relay = Relay::bind(config).expect("cannot bind");
    println!("relay listening on {}", relay.local_addr());

    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst)).expect("cannot set Ctrl-C handler");

    let r = relay.run(&stop);
    println!("to server: forwarded={} dropped={} bytes={}", r.to_server_forwarded, r.to_server_dropped, r.to_server_bytes);
    println!("to client: forwarded={} dropped={} bytes={}", r.to_client_forwarded, r.to_client_dropped, r.to_client_bytes);
    println!("SUMMARY role=relay forwarded={} dropped={} bytes={}", r.forwarded(), r.dropped(), r.bytes());
}
