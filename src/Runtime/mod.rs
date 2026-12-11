//! 频率控制日志底层无锁单调时钟与原子判定原语。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// 返回自进程首次限流检查起的单调递增纳秒时间戳（始终 `>= 1`，保留 `0` 作为“尚未输出过”哨兵）。
#[inline]
#[must_use]
pub fn steady_now_ns() -> u64
{
    let now = Instant::now();
    let origin = *PROCESS_START.get_or_init(|| now);
    let elapsed = now.saturating_duration_since(origin).as_nanos();
    let clamped = u64::try_from(elapsed).unwrap_or(u64::MAX - 1);
    clamped.saturating_add(1)
}

/// 仅首次放行：首次返回 `true`，后续全部纯只读快速返回 `false`；并发命中严格仅放行 1 线程。
#[inline]
#[must_use]
pub fn once_should_log(logged: &AtomicBool) -> bool
{
    if logged.load(Ordering::Relaxed)
    {
        return false;
    }
    !logged.swap(true, Ordering::AcqRel)
}

/// 跳过首次、放行后续：首次返回 `false`，第 2 次及以后纯只读快速返回 `true`。
#[inline]
#[must_use]
pub fn skipfirst_should_log(skipped_first: &AtomicBool) -> bool
{
    if skipped_first.load(Ordering::Relaxed)
    {
        return true;
    }
    skipped_first.swap(true, Ordering::AcqRel)
}

/// 限流放行判定（无锁 CAS）：首次命中放行；距上次放行不足 `period_ms` 毫秒则拦截。
///
/// - 并发线程同时跨过窗口边界时，仅 CAS 获胜的 1 个线程返回 `true`，避免重复突发打印；
/// - `period_ms == 0` 时每次都放行（与 ROS2 语义一致）。
#[inline]
#[must_use]
pub fn throttle_should_log(last_ns: &AtomicU64, now_ns: u64, period_ms: u64) -> bool
{
    let interval_ns = period_ms.saturating_mul(1_000_000);
    let mut prev = last_ns.load(Ordering::Relaxed);
    loop
    {
        let should_log = prev == 0 || now_ns.saturating_sub(prev) >= interval_ns;
        if !should_log
        {
            return false;
        }
        match last_ns.compare_exchange_weak(prev, now_ns, Ordering::AcqRel, Ordering::Relaxed)
        {
            Ok(_) => return true,
            Err(actual) => prev = actual,
        }
    }
}

/// 使用单调时钟执行限流判定（首参严格限定为 `u64` 毫秒，与 `Duration::from_millis(u64)` 对齐）。
#[inline]
#[must_use]
pub fn throttle_should_log_now(last_ns: &AtomicU64, period_ms: u64) -> bool
{
    throttle_should_log(last_ns, steady_now_ns(), period_ms)
}

/// 跳过首次 + 限流组合判定（严格对齐 ROS2 `SKIPFIRST_THROTTLE` 语义）：
/// 第 1 次命中仅置位跳过且不消耗限流窗口；第 2 次立即放行并开启限流计时。
#[inline]
#[must_use]
pub fn skipfirst_throttle_should_log_now(
    skipped_first: &AtomicBool,
    last_ns: &AtomicU64,
    period_ms: u64,
) -> bool
{
    if !skipfirst_should_log(skipped_first)
    {
        return false;
    }
    throttle_should_log_now(last_ns, period_ms)
}

#[cfg(test)]
mod tests
{
    use super::*;
    use std::sync::{Arc, Barrier};
    use std::thread;

    #[test]
    fn throttle_logic_handles_exact_boundaries_zero_and_u64_max()
    {
        let last_ns = AtomicU64::new(0);
        // 首次放行
        assert!(throttle_should_log(&last_ns, 1_000_000_000, 1000));
        // 仅过 999ms 拦截
        assert!(!throttle_should_log(&last_ns, 1_999_000_000, 1000));
        // 恰好 1000ms 放行
        assert!(throttle_should_log(&last_ns, 2_000_000_000, 1000));
        // 0ms 周期每次放行
        assert!(throttle_should_log(&last_ns, 2_000_000_000, 0));
        // u64::MAX 防乘法溢出
        assert!(!throttle_should_log(&last_ns, 3_000_000_000, u64::MAX));
    }

    #[test]
    fn steady_now_ns_is_nonzero_and_monotonic()
    {
        let t1 = steady_now_ns();
        let t2 = steady_now_ns();
        assert!(t1 >= 1);
        assert!(t2 >= t1);
    }

    #[test]
    fn concurrent_threads_respect_strict_once_skipfirst_and_throttle_counts()
    {
        const THREADS: usize = 8;

        let barrier = Arc::new(Barrier::new(THREADS));
        let once_flag = Arc::new(AtomicBool::new(false));
        let skip_flag = Arc::new(AtomicBool::new(false));
        let throttle_ns = Arc::new(AtomicU64::new(0));

        let mut handles = Vec::with_capacity(THREADS);
        for _ in 0..THREADS
        {
            let b = Arc::clone(&barrier);
            let of = Arc::clone(&once_flag);
            let sf = Arc::clone(&skip_flag);
            let tn = Arc::clone(&throttle_ns);
            handles.push(thread::spawn(move || {
                b.wait();
                let o = usize::from(once_should_log(&of));
                let s = usize::from(skipfirst_should_log(&sf));
                let t = usize::from(throttle_should_log(&tn, 5_000_000_000, 1000));
                (o, s, t)
            }));
        }

        let (mut once_sum, mut skip_sum, mut throttle_sum) = (0, 0, 0);
        for h in handles
        {
            let (o, s, t) = h.join().unwrap();
            once_sum += o;
            skip_sum += s;
            throttle_sum += t;
        }
        assert_eq!(once_sum, 1);
        assert_eq!(skip_sum, THREADS - 1);
        assert_eq!(throttle_sum, 1);
    }
}
