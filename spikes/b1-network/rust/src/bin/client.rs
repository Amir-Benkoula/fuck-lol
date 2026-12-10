//! Runs the spike client at 30 Hz until its inputs are acked, the session ends or Ctrl-C.
//! Thin wrapper around `net_spike::Client`.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use net_spike::{Client, ClientConfig, ClientState, TICK_RATE};

fn main() {
    let mut config = ClientConfig::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args.next().unwrap_or_default();
        match arg.as_str() {
            "--server" => config.server = value.parse().expect("--server needs ip:port"),
            "--inputs" => config.inputs = value.parse().expect("--inputs needs a number"),
            _ => {
                eprintln!("usage: client [--server ip:port] [--inputs n]");
                std::process::exit(2);
            }
        }
    }
    let wanted = config.inputs;
    let mut client = Client::connect(config).expect("cannot bind");
    println!("client on {}", client.local_addr());

    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst)).expect("cannot set Ctrl-C handler");

    let start = Instant::now();
    let period = Duration::from_nanos(1_000_000_000 / TICK_RATE as u64);
    let mut n: u32 = 0;
    while !stop.load(Ordering::SeqCst)
        && !matches!(client.state(), ClientState::Disconnected(_))
        && client.report().highest_input_ack < wanted
    {
        client.tick(start.elapsed());
        n += 1;
        if let Some(wait) = (start + period * n).checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let end_state = client.state();
    client.close();
    let r = client.report();
    match r.connect_time {
        Some(t) => println!("connect time: {:.1} ms", t.as_secs_f64() * 1000.0),
        None => println!("connect time: never connected"),
    }
    println!("end state: {end_state:?}");
    println!(
        "bytes per second: sent {:.0}, received {:.0} (UDP payload)",
        r.bytes_sent as f64 / secs,
        r.bytes_received as f64 / secs
    );
    println!(
        "SUMMARY role=client inputs_sent={} snapshots_received={} snapshots_applied={} stale_dropped={} rtt_ms_avg={}",
        r.inputs_sent, r.snapshots_received, r.snapshots_applied, r.stale_dropped, r.rtt_ms_avg()
    );
    if r.highest_input_ack < wanted {
        std::process::exit(1);
    }
}
