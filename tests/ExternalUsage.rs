//! 外部集成测试：模拟第三方工程仅依赖 `Xlog-rust`（不直接 `use log`），
//! 验证 `Proxy.rs` 单条 `pub use Xlog::{...};` 与全部 25 个全大写宏的精确行为。

#[allow(non_snake_case)]
mod Proxy
{
    // 验证下游工程可以用单条 pub use 一次性导出全部 25 个宏，零冲突、零警告！
    pub use Xlog::{
        DEBUG, DEBUG_ONCE, DEBUG_SKIPFIRST, DEBUG_SKIPFIRST_THROTTLE, DEBUG_THROTTLE,
        ERROR, ERROR_ONCE, ERROR_SKIPFIRST, ERROR_SKIPFIRST_THROTTLE, ERROR_THROTTLE,
        INFO, INFO_ONCE, INFO_SKIPFIRST, INFO_SKIPFIRST_THROTTLE, INFO_THROTTLE,
        TRACE, TRACE_ONCE, TRACE_SKIPFIRST, TRACE_SKIPFIRST_THROTTLE, TRACE_THROTTLE,
        WARN, WARN_ONCE, WARN_SKIPFIRST, WARN_SKIPFIRST_THROTTLE, WARN_THROTTLE,
    };
}

use std::sync::{Arc, Barrier, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use Proxy::*;
use Xlog::__private::log as log_backend;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CapturedRecord
{
    level: log_backend::Level,
    target: String,
    message: String,
}

struct CaptureLogger
{
    records: Mutex<Vec<CapturedRecord>>,
}

impl log_backend::Log for CaptureLogger
{
    fn enabled(&self, metadata: &log_backend::Metadata<'_>) -> bool
    {
        metadata.level() <= log_backend::max_level()
    }

    fn log(&self, record: &log_backend::Record<'_>)
    {
        if self.enabled(record.metadata())
            && let Ok(mut guard) = self.records.lock()
        {
            guard.push(CapturedRecord
            {
                level: record.level(),
                target: record.target().to_owned(),
                message: record.args().to_string(),
            });
        }
    }

    fn flush(&self) {}
}

static CAPTURE_LOGGER: OnceLock<&'static CaptureLogger> = OnceLock::new();
static TEST_SERIAL_LOCK: Mutex<()> = Mutex::new(());

fn acquire_capture_guard() -> (std::sync::MutexGuard<'static, ()>, &'static CaptureLogger)
{
    let guard = TEST_SERIAL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let logger = *CAPTURE_LOGGER.get_or_init(|| {
        let boxed = Box::new(CaptureLogger
        {
            records: Mutex::new(Vec::new()),
        });
        let leaked: &'static CaptureLogger = Box::leak(boxed);
        let _ = log_backend::set_logger(leaked);
        leaked
    });
    log_backend::set_max_level(log_backend::LevelFilter::Trace);
    if let Ok(mut records) = logger.records.lock()
    {
        records.clear();
    }
    (guard, logger)
}

fn take_records(logger: &'static CaptureLogger) -> Vec<CapturedRecord>
{
    let mut records = logger
        .records
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::take(&mut *records)
}

#[test]
fn basic_uppercase_macros_and_targets_work()
{
    let (_guard, logger) = acquire_capture_guard();
    TRACE!("t {}", 1);
    DEBUG!("d {}", 2);
    INFO!("i {}", 3);
    WARN!("w {}", 4);
    ERROR!(target: "radar.io", "e {}", 5);

    let logs = take_records(logger);
    assert_eq!(logs.len(), 5);
    assert_eq!(logs[0].level, log_backend::Level::Trace);
    assert_eq!(logs[0].message, "t 1");
    assert_eq!(logs[1].level, log_backend::Level::Debug);
    assert_eq!(logs[2].level, log_backend::Level::Info);
    assert_eq!(logs[3].level, log_backend::Level::Warn);
    assert_eq!(logs[4].level, log_backend::Level::Error);
    assert_eq!(logs[4].target, "radar.io");
    assert_eq!(logs[4].message, "e 5");
}

#[test]
fn once_macros_respect_level_short_circuit_and_log_strictly_once()
{
    let (_guard, logger) = acquire_capture_guard();

    // 关闭 DEBUG 时：既不求值参数，也不消耗 ONCE 唯一机会
    log_backend::set_max_level(log_backend::LevelFilter::Info);
    let mut eval_count = 0usize;
    for i in 0..5
    {
        DEBUG_ONCE!("debug once {}", {
            eval_count += 1;
            i
        });
    }
    assert_eq!(eval_count, 0);
    assert_eq!(take_records(logger), Vec::new());

    // 开启 TRACE 后：首次命中正常输出一次
    log_backend::set_max_level(log_backend::LevelFilter::Trace);
    for i in 0..5
    {
        TRACE_ONCE!("trace {}", i);
        DEBUG_ONCE!("debug {}", {
            eval_count += 1;
            i
        });
        INFO_ONCE!("info {}", i);
        WARN_ONCE!("warn {}", i);
        ERROR_ONCE!(target: "radar.algo", "error {}", i);
    }
    assert_eq!(eval_count, 1);

    let logs = take_records(logger);
    assert_eq!(logs.len(), 5);
    assert_eq!(logs[0].message, "trace 0");
    assert_eq!(logs[1].message, "debug 0");
    assert_eq!(logs[2].message, "info 0");
    assert_eq!(logs[3].message, "warn 0");
    assert_eq!(logs[4].target, "radar.algo");
    assert_eq!(logs[4].message, "error 0");
}

#[test]
fn skipfirst_macros_skip_first_hit_and_log_rest()
{
    let (_guard, logger) = acquire_capture_guard();
    let mut eval_count = 0usize;

    for i in 0..4
    {
        TRACE_SKIPFIRST!("t {}", i);
        DEBUG_SKIPFIRST!("d {}", {
            eval_count += 1;
            i
        });
        INFO_SKIPFIRST!("i {}", i);
        WARN_SKIPFIRST!("w {}", i);
        ERROR_SKIPFIRST!(target: "radar.net", "e {}", i);
    }

    assert_eq!(eval_count, 3);
    let logs = take_records(logger);
    assert_eq!(logs.len(), 15);
    assert_eq!(logs[0].message, "t 1");
    assert_eq!(logs[4].target, "radar.net");
    assert_eq!(logs[14].message, "e 3");
}

#[test]
fn throttle_macros_limit_frequency_with_u64_period()
{
    fn hit_throttled(iter: usize, evals: &mut usize)
    {
        INFO_THROTTLE!(35, "loop {}", {
            *evals += 1;
            iter
        });
    }

    let (_guard, logger) = acquire_capture_guard();
    let mut eval_count = 0usize;
    let period_var: u64 = 40;

    for i in 0..10
    {
        ERROR_THROTTLE!(40, "err {}", {
            eval_count += 1;
            i
        });
        WARN_THROTTLE!(period_var, "warn {}", i);
        INFO_THROTTLE!(target: "radar.pipe", 40u64, "info {}", i);
        DEBUG_THROTTLE!(40, "debug {}", i);
        TRACE_THROTTLE!(period_var, "trace {}", i);
    }
    assert_eq!(eval_count, 1);
    let first_wave = take_records(logger);
    assert_eq!(first_wave.len(), 5);
    assert_eq!(first_wave[0].message, "err 0");
    assert_eq!(first_wave[2].target, "radar.pipe");

    for i in 0..3
    {
        DEBUG_THROTTLE!(0, "zero {}", i);
        INFO_THROTTLE!(u64::MAX, "max {}", i);
    }
    assert_eq!(take_records(logger).len(), 4);

    let mut loop_evals = 0usize;
    for i in 0..5
    {
        hit_throttled(i, &mut loop_evals);
    }
    assert_eq!(loop_evals, 1);
    thread::sleep(Duration::from_millis(40));
    hit_throttled(99, &mut loop_evals);
    assert_eq!(loop_evals, 2);
    let loop_logs = take_records(logger);
    assert_eq!(loop_logs.len(), 2);
    assert_eq!(loop_logs[0].message, "loop 0");
    assert_eq!(loop_logs[1].message, "loop 99");
}

#[test]
fn skipfirst_throttle_macros_follow_exact_ros2_semantics()
{
    fn hit_sf_throttle(iter: usize, evals: &mut usize)
    {
        DEBUG_SKIPFIRST_THROTTLE!(35, "sf {}", {
            *evals += 1;
            iter
        });
    }

    let (_guard, logger) = acquire_capture_guard();
    let mut evals = 0usize;

    for i in 0..6
    {
        hit_sf_throttle(i, &mut evals);
    }
    assert_eq!(evals, 1);
    let first_wave = take_records(logger);
    assert_eq!(first_wave.len(), 1);
    assert_eq!(first_wave[0].message, "sf 1");

    thread::sleep(Duration::from_millis(40));
    hit_sf_throttle(10, &mut evals);
    assert_eq!(evals, 2);
    let second_wave = take_records(logger);
    assert_eq!(second_wave.len(), 1);
    assert_eq!(second_wave[0].message, "sf 10");

    for i in 0..3
    {
        TRACE_SKIPFIRST_THROTTLE!(100, "t {}", i);
        INFO_SKIPFIRST_THROTTLE!(100, "i {}", i);
        WARN_SKIPFIRST_THROTTLE!(100, "w {}", i);
        ERROR_SKIPFIRST_THROTTLE!(target: "radar.qc", 100, "e {}", i);
    }
    let other_logs = take_records(logger);
    assert_eq!(other_logs.len(), 4);
    assert_eq!(other_logs[3].target, "radar.qc");
}

#[test]
fn target_expression_is_evaluated_once_and_same_line_macros_are_independent()
{
    let (_guard, logger) = acquire_capture_guard();
    let mut target_evals = 0usize;
    INFO_THROTTLE!(target: {
        target_evals += 1;
        "radar.once_eval"
    }, 1000, "check target");
    assert_eq!(target_evals, 1);

    for i in 0..3
    {
        INFO_ONCE!("left {}", i); INFO_ONCE!("right {}", i);
    }
    let logs = take_records(logger);
    assert_eq!(logs.len(), 3);
    assert_eq!(logs[0].target, "radar.once_eval");
    assert_eq!(logs[1].message, "left 0");
    assert_eq!(logs[2].message, "right 0");
}

#[test]
fn concurrent_threads_respect_strict_macro_counts()
{
    const THREADS: usize = 8;

    let (_guard, logger) = acquire_capture_guard();
    let barrier = Arc::new(Barrier::new(THREADS));
    let mut handles = Vec::with_capacity(THREADS);

    for tid in 0..THREADS
    {
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            b.wait();
            INFO_ONCE!(target: "conc.once", "tid={tid}");
            WARN_SKIPFIRST!(target: "conc.skip", "tid={tid}");
            ERROR_THROTTLE!(target: "conc.thr", 1000, "tid={tid}");
            DEBUG_SKIPFIRST_THROTTLE!(target: "conc.sfthr", 1000, "tid={tid}");
        }));
    }

    for h in handles
    {
        h.join().unwrap();
    }

    let logs = take_records(logger);
    assert_eq!(logs.iter().filter(|r| r.target == "conc.once").count(), 1);
    assert_eq!(logs.iter().filter(|r| r.target == "conc.skip").count(), THREADS - 1);
    assert_eq!(logs.iter().filter(|r| r.target == "conc.thr").count(), 1);
    assert_eq!(logs.iter().filter(|r| r.target == "conc.sfthr").count(), 1);
}

#[test]
fn target_temporary_lifetime_and_short_circuit_evaluation_work()
{
    let (_guard, logger) = acquire_capture_guard();

    // 1) 验证临时 String 的 .as_str() 与 &String 借用在四类宏中均能合法编译与运行（修复原 E0716 BUG）
    let owned = String::from("owned.target");
    for iter in 0..2
    {
        INFO_ONCE!(target: format!("dyn.{}", 1).as_str(), "temp once {iter}");
        WARN_SKIPFIRST!(target: &owned, "owned skip {iter}");
        WARN_SKIPFIRST!(target: format!("dyn.{}", 2).as_str(), "temp skip {iter}");
        ERROR_THROTTLE!(target: format!("dyn.{}", 3).as_str(), 1000, "temp thr {iter}");
        DEBUG_SKIPFIRST_THROTTLE!(target: format!("dyn.{}", 4).as_str(), 1000, "temp sfthr {iter}");
    }

    let logs = take_records(logger);
    // iter=0: ONCE(dyn.1) + THROTTLE(dyn.3) = 2条
    // iter=1: SKIPFIRST(&owned) + SKIPFIRST(dyn.2) + SKIPFIRST_THROTTLE(dyn.4) = 3条
    assert_eq!(logs.len(), 5);
    assert_eq!(logs[0].target, "dyn.1");
    assert_eq!(logs[1].target, "dyn.3");
    assert_eq!(logs[2].target, "owned.target");
    assert_eq!(logs[3].target, "dyn.2");
    assert_eq!(logs[4].target, "dyn.4");

    // 2) 验证关闭级别、ONCE 已触发、THROTTLE 窗口期内均完全短路不求值 target 表达式
    log_backend::set_max_level(log_backend::LevelFilter::Warn);
    let mut disabled_target_evals = 0usize;
    for _ in 0..5
    {
        INFO_ONCE!(target: {
            disabled_target_evals += 1;
            "never.eval"
        }, "disabled");
        DEBUG_THROTTLE!(target: {
            disabled_target_evals += 1;
            "never.eval"
        }, 100, "disabled");
        TRACE_SKIPFIRST!(target: {
            disabled_target_evals += 1;
            "never.eval"
        }, "disabled");
        DEBUG_SKIPFIRST_THROTTLE!(target: {
            disabled_target_evals += 1;
            "never.eval"
        }, 100, "disabled");
    }
    assert_eq!(disabled_target_evals, 0);

    // 3) 开启后，ONCE 仅求值 target 1 次；THROTTLE 窗口期内后续命中不求值 target
    log_backend::set_max_level(log_backend::LevelFilter::Trace);
    let mut once_target_evals = 0usize;
    let mut throttle_target_evals = 0usize;
    for i in 0..5
    {
        INFO_ONCE!(target: {
            once_target_evals += 1;
            "eval.once"
        }, "once {i}");
        INFO_THROTTLE!(target: {
            throttle_target_evals += 1;
            "eval.thr"
        }, 60_000, "thr {i}");
    }
    assert_eq!(once_target_evals, 1);
    assert_eq!(throttle_target_evals, 1);
    let eval_logs = take_records(logger);
    assert_eq!(eval_logs.len(), 2);
}

#[test]
fn skipfirst_disabled_level_does_not_consume_first_skip()
{
    let (_guard, logger) = acquire_capture_guard();
    log_backend::set_max_level(log_backend::LevelFilter::Warn);

    for i in 0..3
    {
        INFO_SKIPFIRST!("should not consume {i}");
        INFO_SKIPFIRST_THROTTLE!(1000, "should not consume sfthr {i}");
    }
    assert_eq!(take_records(logger), Vec::new());

    log_backend::set_max_level(log_backend::LevelFilter::Trace);
    for i in 0..3
    {
        INFO_SKIPFIRST!("after enable {i}");
        INFO_SKIPFIRST_THROTTLE!(60_000, "after enable sfthr {i}");
    }
    let logs = take_records(logger);
    // SKIPFIRST: i=0 跳过，i=1、2 输出（2条）；SKIPFIRST_THROTTLE: i=0 跳过，i=1 输出，i=2 限流（1条）
    assert_eq!(logs.len(), 3);
    assert_eq!(logs[0].message, "after enable 1");
    assert_eq!(logs[1].message, "after enable sfthr 1");
    assert_eq!(logs[2].message, "after enable 2");
}
