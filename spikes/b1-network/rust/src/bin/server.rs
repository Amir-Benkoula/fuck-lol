//! Runs the spike server at 30 Hz until Ctrl-C. Thin wrapper around `net_spike::Server`.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use net_spike::{Server, ServerConfig, TICK_RATE};

fn main() {
    let mut config = ServerConfig::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--bind", Some(addr)) => config.bind = addr.parse().expect("--bind needs ip:port"),
            _ => {
                eprintln!("usage: server [--bind ip:port]");
                std::process::exit(2);
            }
        }
    }
    let mut server = Server::bind(config).expect("cannot bind");
    println!("listening on {}", server.local_addr());
    println!("receive buffer obtained: {} bytes", server.report().recv_buffer);

    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst)).expect("cannot set Ctrl-C handler");

    // Ticks are scheduled from the start instant, so they do not drift.
    let start = Instant::now();
    let period = Duration::from_nanos(1_000_000_000 / TICK_RATE as u64);
    let mut n: u32 = 0;
    let mut seen = server.report().clone();
    while !stop.load(Ordering::SeqCst) {
        server.tick(start.elapsed());
        let r = server.report();
        let t = start.elapsed().as_secs_f64();
        for (now, before, what) in [
            (r.slots_created, seen.slots_created, "slot created (pending)"),
            (r.slots_confirmed, seen.slots_confirmed, "slot confirmed"),
            (r.slots_timed_out, seen.slots_timed_out, "slot freed: timeout"),
            (r.slots_disconnected, seen.slots_disconnected, "slot freed: disconnect"),
        ] {
            for _ in before..now {
                println!("[{t:8.3}s] {what}");
            }
        }
        seen = r.clone();
        n += 1;
        if let Some(wait) = (start + period * n).checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    server.close();
    let r = server.report();
    println!(
        "SUMMARY role=server inputs={} in_order={} duplicates={} malformed_dropped={} snapshots_sent={}",
        r.inputs, r.in_order, r.duplicates, r.malformed_dropped(), r.snapshots_sent
    );
}
