//! Process-wide wall clock for the phase timing of one CLI invocation.

use std::sync::OnceLock;
use std::time::Instant;

static MAIN_START: OnceLock<(Instant, u64)> = OnceLock::new();

/// Records the entry of `main` and returns the process age at that point in microseconds.
///
/// The age comes from `/proc/self/stat` and `/proc/uptime`, which both have a
/// resolution of 10 ms, so it is exact to about one clock tick. It is 0 when
/// `/proc` is unavailable.
pub fn mark_main() -> u64 {
    let startup_us = process_age_us().unwrap_or(0);
    let _ = MAIN_START.set((Instant::now(), startup_us));
    startup_us
}

/// Microseconds from process start to now, or since `mark_main` when `/proc` is unavailable.
pub fn wall_us() -> u64 {
    match MAIN_START.get() {
        Some((start, startup_us)) => startup_us + start.elapsed().as_micros() as u64,
        None => 0,
    }
}

/// Microseconds from `mark_main` to now.
pub fn since_main_us() -> u64 {
    MAIN_START
        .get()
        .map_or(0, |(start, _)| start.elapsed().as_micros() as u64)
}

fn process_age_us() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after_comm = stat.rsplit_once(')')?.1;
    let start_ticks: u64 = after_comm.split_whitespace().nth(19)?.parse().ok()?;
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    let uptime_s: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    let now_ticks = (uptime_s * 100.0) as u64;
    Some(now_ticks.saturating_sub(start_ticks) * 10_000)
}
