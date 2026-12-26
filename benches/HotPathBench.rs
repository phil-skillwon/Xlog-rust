//! Zero-dependency micro-benchmark measuring Xlog hot-path latency against a real `log4rs::Logger`.

use std::hint::black_box;
use std::time::Instant;

use log::LevelFilter;
use log4rs::config::{Config, Logger, Root};
use Xlog::{
    DEBUG_ONCE, DEBUG_THROTTLE, INFO_ONCE, INFO_SKIPFIRST, INFO_SKIPFIRST_THROTTLE, INFO_THROTTLE,
};

fn init_noop_log4rs()
{
    // No appenders attached: exercises full `log4rs::Logger` dispatch (`ArcSwap` + `ConfiguredLogger::find`
    // + level check) with zero disk/console I/O jitter.
    let config = Config::builder()
        .logger(Logger::builder().build("hot::disabled", LevelFilter::Warn))
        .logger(Logger::builder().build("hot::deep::sub::module", LevelFilter::Info))
        .build(Root::builder().build(LevelFilter::Info))
        .expect("valid log4rs config");
    let _ = log4rs::init_config(config).expect("init noop log4rs");
}

fn run_bench<F>(name: &str, iters: u64, mut f: F)
where F: FnMut(u64)
{
    for i in 0..10_000
    {
        f(i);
    }
    let start = Instant::now();
    for i in 0..iters
    {
        f(black_box(i));
    }
    let elapsed = start.elapsed();
    let ns_per_op = elapsed.as_nanos() as f64 / iters as f64;
    println!("{name:<48} | {iters:>10} iters | {ns_per_op:>8.2} ns/op");
}

fn main()
{
    init_noop_log4rs();
    println!(
        "=== Xlog Hot-Path Micro-Benchmark (log4rs zero-I/O, {}) ===",
        if cfg!(debug_assertions) { "debug" } else { "--release" }
    );

    const N: u64 = if cfg!(debug_assertions) { 10_000 } else { 5_000_000 };

    run_bench("S1: DEBUG_ONCE! (level globally disabled)", N, |i| {
        DEBUG_ONCE!("disabled {}", i);
    });

    run_bench("S2: DEBUG_THROTTLE! (level globally disabled)", N, |i| {
        DEBUG_THROTTLE!(1000, "disabled {}", i);
    });

    run_bench("S3: INFO_ONCE! (already fired, default target)", N, |i| {
        INFO_ONCE!("once {}", i);
    });

    run_bench("S4: INFO_ONCE! (already fired, explicit target)", N, |i| {
        INFO_ONCE!(target: "hot::deep::sub::module", "once {}", i);
    });

    run_bench("S5: INFO_THROTTLE!(60s) (suppressed in window)", N, |i| {
        INFO_THROTTLE!(60_000, "throttled {}", i);
    });

    run_bench(
        "S6: INFO_SKIPFIRST_THROTTLE!(60s) (suppressed)",
        N,
        |i| {
            INFO_SKIPFIRST_THROTTLE!(60_000, "sf_throttled {}", i);
        },
    );

    run_bench("S7: INFO_SKIPFIRST! (post-first emit, log4rs)", N, |i| {
        INFO_SKIPFIRST!(target: "hot::deep::sub::module", "skipfirst {}", i);
    });

    run_bench(
        "S8: INFO_THROTTLE!(0ms) (unthrottled emit)",
        N,
        |i| {
            INFO_THROTTLE!(0, "zero_period {}", i);
        },
    );

    run_bench(
        "S9: INFO_ONCE! (target disabled, max_level=Info)",
        N,
        |i| {
            INFO_ONCE!(target: "hot::disabled", "disabled_target {}", i);
        },
    );
}
