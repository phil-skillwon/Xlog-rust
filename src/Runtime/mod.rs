//! 频率控制日志底层无锁单调时钟与原子判定原语。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// 限流状态哨兵：尚未命中 / 尚未输出过。
pub const STATE_UNSEEN: u64 = 0;

/// 组合状态哨兵：已完成 `SKIPFIRST` 首次跳过，尚未输出第 2 次日志。
pub const STATE_SKIPPED_FIRST: u64 = 1;

/// [`steady_now_ns`] 返回的最小合法纳秒时间戳（保留 `0`/`1` 作为状态哨兵）。
pub const MIN_TIMESTAMP_NS: u64 = 2;

/// [`steady_now_ns`] 返回的最大合法纳秒时间戳（保留 `u64::MAX` 作为 C-ABI 抑制哨兵，与全部时间戳严格互斥）。
pub const MAX_TIMESTAMP_NS: u64 = u64::MAX - 1;

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

#[cold]
#[inline(never)]
fn init_process_start(now: Instant) -> Instant
{
    *PROCESS_START.get_or_init(|| now)
}

#[cold]
#[inline(never)]
fn once_claim_slow(logged: &AtomicBool) -> bool
{
    !logged.swap(true, Ordering::AcqRel)
}

#[cold]
#[inline(never)]
fn skipfirst_claim_slow(skipped_first: &AtomicBool) -> bool
{
    skipped_first.swap(true, Ordering::AcqRel)
}

/// 返回自进程首次限流检查起的单调递增纳秒时间戳（始终 `>= 2`，保留 `0`/`1` 作为状态哨兵）。
#[inline]
#[must_use]
pub fn steady_now_ns() -> u64
{
    let now = Instant::now();
    let origin = match PROCESS_START.get()
    {
        Some(&t) => t,
        None => init_process_start(now),
    };
    let elapsed = now.saturating_duration_since(origin);
    // 纯 u64 饱和运算，避免 32 位/嵌入式平台上的 u128 乘法开销。
    let elapsed_ns = elapsed
        .as_secs()
        .saturating_mul(1_000_000_000)
        .saturating_add(u64::from(elapsed.subsec_nanos()));
    elapsed_ns
        .min(MAX_TIMESTAMP_NS - MIN_TIMESTAMP_NS)
        .saturating_add(MIN_TIMESTAMP_NS)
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
    once_claim_slow(logged)
}

/// 基于单个 `AtomicU64` 状态的 `ONCE` 判定（供 C-ABI / Python 统一 8 字节调用点状态使用）。
#[inline]
#[must_use]
pub fn once_u64_should_log(state: &AtomicU64) -> bool
{
    if state.load(Ordering::Relaxed) != STATE_UNSEEN
    {
        return false;
    }
    once_u64_claim_slow(state)
}

#[cold]
#[inline(never)]
fn once_u64_claim_slow(state: &AtomicU64) -> bool
{
    state.swap(STATE_SKIPPED_FIRST, Ordering::AcqRel) == STATE_UNSEEN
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
    skipfirst_claim_slow(skipped_first)
}

/// 基于单个 `AtomicU64` 状态的 `SKIPFIRST` 判定（供 C-ABI / Python 统一 8 字节调用点状态使用）。
#[inline]
#[must_use]
pub fn skipfirst_u64_should_log(state: &AtomicU64) -> bool
{
    if state.load(Ordering::Relaxed) != STATE_UNSEEN
    {
        return true;
    }
    skipfirst_u64_claim_slow(state)
}

#[cold]
#[inline(never)]
fn skipfirst_u64_claim_slow(state: &AtomicU64) -> bool
{
    state.swap(STATE_SKIPPED_FIRST, Ordering::AcqRel) != STATE_UNSEEN
}

/// 限流放行判定（无锁 CAS）：首次命中放行；距上次放行不足 `period_ms` 毫秒则拦截。
///
/// - 并发线程同时跨过窗口边界时，仅 CAS 获胜的 1 个线程返回 `true`，避免重复突发打印；
/// - `period_ms == 0` 时每次都放行（与 ROS2 语义一致），且通过 `fetch_max` 保证时间戳绝不倒退；
/// - 若外部直接传入 `now_ns < MIN_TIMESTAMP_NS`，会自动钳位到 `MIN_TIMESTAMP_NS`，防止污染哨兵值。
#[inline]
#[must_use]
pub fn throttle_should_log(last_ns: &AtomicU64, now_ns: u64, period_ms: u64) -> bool
{
    let safe_now = now_ns.clamp(MIN_TIMESTAMP_NS, MAX_TIMESTAMP_NS);
    if period_ms == 0
    {
        last_ns.fetch_max(safe_now, Ordering::AcqRel);
        return true;
    }

    let interval_ns = period_ms.saturating_mul(1_000_000);
    let mut prev = last_ns.load(Ordering::Relaxed);
    loop
    {
        if prev >= MIN_TIMESTAMP_NS && safe_now.saturating_sub(prev) < interval_ns
        {
            return false;
        }
        match last_ns.compare_exchange_weak(prev, safe_now, Ordering::AcqRel, Ordering::Relaxed)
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
    if period_ms == 0
    {
        return true;
    }
    throttle_should_log(last_ns, steady_now_ns(), period_ms)
}

/// 两阶段限流第 1 阶段（只读、零原子写、零 CAS）：
/// - 返回 `Some(0)`：尚未输出过，调用方应先校验 `log_enabled!`（关闭目标时零时钟查询）；
/// - 返回 `None`：处于限流窗口内，调用方直接短路跳过 `log_enabled!` 与参数格式化；
/// - 返回 `Some(now_ns)`（`>= MIN_TIMESTAMP_NS`）：窗口已到期，需校验 `log_enabled!` 后进入 [`throttle_commit`]。
#[inline]
#[must_use]
pub fn throttle_precheck(last_ns: &AtomicU64, period_ms: u64) -> Option<u64>
{
    let prev = last_ns.load(Ordering::Relaxed);
    if prev < MIN_TIMESTAMP_NS
    {
        return Some(STATE_UNSEEN);
    }
    let now = steady_now_ns();
    let interval_ns = period_ms.saturating_mul(1_000_000);
    if now.saturating_sub(prev) < interval_ns
    {
        None
    }
    else
    {
        Some(now)
    }
}

/// 两阶段限流第 2 阶段（仅在 `log_enabled!` 通过后调用，标记 `#[cold]` 避免污染调用点指令缓存）。
#[cold]
#[inline(never)]
#[must_use]
pub fn throttle_commit(last_ns: &AtomicU64, hint_now: u64, period_ms: u64) -> bool
{
    let now = if hint_now >= MIN_TIMESTAMP_NS
    {
        hint_now
    }
    else
    {
        steady_now_ns()
    };
    throttle_should_log(last_ns, now, period_ms)
}

/// 单原子 `SKIPFIRST_THROTTLE` 两阶段第 1 阶段（只读、零原子写、仅占 8 字节静态状态）：
/// - `0`（`STATE_UNSEEN`）-> `Some(0)`；
/// - `1`（`STATE_SKIPPED_FIRST`）-> `Some(1)`；
/// - `>= 2`（上次输出时间）：若仍在限流窗口内直接返回 `None` 短路跳过 `log_enabled!`。
#[inline]
#[must_use]
pub fn skipfirst_throttle_precheck(state: &AtomicU64, period_ms: u64) -> Option<u64>
{
    let prev = state.load(Ordering::Relaxed);
    if prev < MIN_TIMESTAMP_NS
    {
        return Some(prev);
    }
    if period_ms == 0
    {
        return Some(STATE_SKIPPED_FIRST);
    }
    let now = steady_now_ns();
    let interval_ns = period_ms.saturating_mul(1_000_000);
    if now.saturating_sub(prev) < interval_ns
    {
        None
    }
    else
    {
        Some(now)
    }
}

/// 单原子 `SKIPFIRST_THROTTLE` 两阶段第 2 阶段（严格线性化：`0 -> 1` 严格仅 1 线程跳过首次，
/// 随后 `1 -> now` 或 `prev -> now` 按限流窗口放行）。
#[cold]
#[inline(never)]
#[must_use]
pub fn skipfirst_throttle_commit(state: &AtomicU64, hint_now: u64, period_ms: u64) -> bool
{
    let mut prev = state.load(Ordering::Relaxed);
    if prev == STATE_UNSEEN
    {
        match state.compare_exchange(
            STATE_UNSEEN,
            STATE_SKIPPED_FIRST,
            Ordering::AcqRel,
            Ordering::Relaxed,
        )
        {
            Ok(_) => return false,
            Err(actual) => prev = actual,
        }
    }

    if period_ms == 0
    {
        return true;
    }

    let now = if hint_now >= MIN_TIMESTAMP_NS
    {
        hint_now.min(MAX_TIMESTAMP_NS)
    }
    else
    {
        steady_now_ns()
    };
    let interval_ns = period_ms.saturating_mul(1_000_000);
    loop
    {
        if prev >= MIN_TIMESTAMP_NS && now.saturating_sub(prev) < interval_ns
        {
            return false;
        }
        match state.compare_exchange_weak(prev, now, Ordering::AcqRel, Ordering::Relaxed)
        {
            Ok(_) => return true,
            Err(actual) => prev = actual,
        }
    }
}

/// 基于单个 `AtomicU64` 状态的 `SKIPFIRST_THROTTLE` 一步判定（供 C-ABI / Python 使用）。
#[inline]
#[must_use]
pub fn skipfirst_throttle_state_should_log_now(state: &AtomicU64, period_ms: u64) -> bool
{
    match skipfirst_throttle_precheck(state, period_ms)
    {
        Some(hint) => skipfirst_throttle_commit(state, hint, period_ms),
        None => false,
    }
}

/// 跳过首次 + 限流组合判定（向后兼容双原子签名，严格对齐 ROS2 `SKIPFIRST_THROTTLE` 语义）：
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
    fn throttle_zero_period_never_regresses_timestamp_and_clamps_sentinel()
    {
        let last_ns = AtomicU64::new(0);
        // 外部传入 now_ns == 0 不会将哨兵值写回 0
        assert!(throttle_should_log(&last_ns, 0, 1000));
        assert_eq!(last_ns.load(Ordering::Relaxed), MIN_TIMESTAMP_NS);
        // 紧接着在窗口内应被拦截（此前若写回 0 会导致错误放行）
        assert!(!throttle_should_log(&last_ns, 500_000_000, 1000));

        // 时间推进到 5s
        assert!(throttle_should_log(&last_ns, 5_000_000_000, 1000));
        assert_eq!(last_ns.load(Ordering::Relaxed), 5_000_000_000);

        // 并发乱序滞后线程以 period_ms == 0 传入较旧时间戳 3s：放行但绝不回退 last_ns
        assert!(throttle_should_log(&last_ns, 3_000_000_000, 0));
        assert_eq!(last_ns.load(Ordering::Relaxed), 5_000_000_000);

        // 后续切回 1000ms 周期，5.5s 处仍正确被拦截（距离 5.0s 仅 500ms）
        assert!(!throttle_should_log(&last_ns, 5_500_000_000, 1000));
        assert!(throttle_should_log(&last_ns, 6_000_000_000, 1000));
    }

    #[test]
    fn steady_now_ns_is_nonzero_and_monotonic()
    {
        let t1 = steady_now_ns();
        let t2 = steady_now_ns();
        assert!(t1 >= MIN_TIMESTAMP_NS);
        assert!(t2 >= t1);
    }

    #[test]
    fn single_atomic_skipfirst_throttle_is_strictly_linearizable()
    {
        const THREADS: usize = 8;

        // 1) period > 0：8 线程同时撞击，严格 1 线程跳过首次、1 线程放行、6 线程被限流
        let barrier = Arc::new(Barrier::new(THREADS));
        let state = Arc::new(AtomicU64::new(STATE_UNSEEN));
        let mut handles = Vec::with_capacity(THREADS);
        for _ in 0..THREADS
        {
            let b = Arc::clone(&barrier);
            let s = Arc::clone(&state);
            handles.push(thread::spawn(move || {
                b.wait();
                usize::from(skipfirst_throttle_state_should_log_now(&s, 1000))
            }));
        }
        let logged: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(logged, 1);

        // 2) period == 0：8 线程同时撞击，严格 1 线程跳过首次、其余 7 线程全部放行
        let barrier0 = Arc::new(Barrier::new(THREADS));
        let state0 = Arc::new(AtomicU64::new(STATE_UNSEEN));
        let mut handles0 = Vec::with_capacity(THREADS);
        for _ in 0..THREADS
        {
            let b = Arc::clone(&barrier0);
            let s = Arc::clone(&state0);
            handles0.push(thread::spawn(move || {
                b.wait();
                usize::from(skipfirst_throttle_state_should_log_now(&s, 0))
            }));
        }
        let logged0: usize = handles0.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(logged0, THREADS - 1);
    }

    #[test]
    fn concurrent_threads_respect_strict_once_skipfirst_and_throttle_counts()
    {
        const THREADS: usize = 8;

        let barrier = Arc::new(Barrier::new(THREADS));
        let once_flag = Arc::new(AtomicBool::new(false));
        let skip_flag = Arc::new(AtomicBool::new(false));
        let throttle_ns = Arc::new(AtomicU64::new(0));
        let once_u64 = Arc::new(AtomicU64::new(STATE_UNSEEN));
        let skip_u64 = Arc::new(AtomicU64::new(STATE_UNSEEN));

        let mut handles = Vec::with_capacity(THREADS);
        for _ in 0..THREADS
        {
            let b = Arc::clone(&barrier);
            let of = Arc::clone(&once_flag);
            let sf = Arc::clone(&skip_flag);
            let tn = Arc::clone(&throttle_ns);
            let ou = Arc::clone(&once_u64);
            let su = Arc::clone(&skip_u64);
            handles.push(thread::spawn(move || {
                b.wait();
                let o = usize::from(once_should_log(&of));
                let s = usize::from(skipfirst_should_log(&sf));
                let t = usize::from(throttle_should_log(&tn, 5_000_000_000, 1000));
                let ou_res = usize::from(once_u64_should_log(&ou));
                let su_res = usize::from(skipfirst_u64_should_log(&su));
                (o, s, t, ou_res, su_res)
            }));
        }

        let (mut once_sum, mut skip_sum, mut throttle_sum, mut ou_sum, mut su_sum) = (0, 0, 0, 0, 0);
        for h in handles
        {
            let (o, s, t, ou, su) = h.join().unwrap();
            once_sum += o;
            skip_sum += s;
            throttle_sum += t;
            ou_sum += ou;
            su_sum += su;
        }
        assert_eq!(once_sum, 1);
        assert_eq!(skip_sum, THREADS - 1);
        assert_eq!(throttle_sum, 1);
        assert_eq!(ou_sum, 1);
        assert_eq!(su_sum, THREADS - 1);
    }
}
