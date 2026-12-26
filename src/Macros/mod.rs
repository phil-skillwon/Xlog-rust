//! ROS2 风格 20 个频率控制日志宏定义（5 级别 × 4 形态，全部直接 `#[macro_export]` 导出）。
//!
//! 每个宏均通过 `$crate::__private` 委托给全局共享单调时钟与无锁 CAS 判定：
//! - **热路径零锁、零堆分配、极简指令体积**：
//!   - `*_ONCE!`：已输出过直接 1 条 `Relaxed` 读短路，完全跳过 `log_enabled!`（免除 `log4rs` 的 `ArcSwap` 与 `HashMap` 查找）；
//!   - `*_SKIPFIRST!`：首次跳过后直达 `log::log!`，免除每次冗余的双重 `log_enabled!` 查找；
//!   - `*_THROTTLE!` / `*_SKIPFIRST_THROTTLE!`：采用单 `AtomicU64`（8 字节）与两阶段预检，窗口期内短路跳过 `log_enabled!` 与 `$target` 求值；
//! - **精确临时借用语义**：`target:` 使用 `match` 绑定延长临时值生命周期，支持 `format!(...).as_str()` 与 `&String` 自动解引用，且在级别关闭或被限频拦截时**零求值**。

#[doc(hidden)]
#[macro_export]
macro_rules! __xlog_once
{
    (target: $target:expr, $level:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
            {
                static __XLOG_ONCE_LOGGED: $crate::__private::AtomicBool =
                    $crate::__private::AtomicBool::new(false);
                if !__XLOG_ONCE_LOGGED.load($crate::__private::Ordering::Relaxed)
                    && __xlog_lvl <= $crate::__private::log::max_level()
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            if $crate::__private::log::log_enabled!(target: __xlog_target, __xlog_lvl)
                                && $crate::__private::once_should_log(&__XLOG_ONCE_LOGGED)
                            {
                                $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                            }
                        }
                    }
                }
            }
        }
    };
    ($level:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
            {
                static __XLOG_ONCE_LOGGED: $crate::__private::AtomicBool =
                    $crate::__private::AtomicBool::new(false);
                if !__XLOG_ONCE_LOGGED.load($crate::__private::Ordering::Relaxed)
                    && __xlog_lvl <= $crate::__private::log::max_level()
                    && $crate::__private::log::log_enabled!(__xlog_lvl)
                    && $crate::__private::once_should_log(&__XLOG_ONCE_LOGGED)
                {
                    $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                }
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __xlog_skipfirst
{
    (target: $target:expr, $level:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
                && __xlog_lvl <= $crate::__private::log::max_level()
            {
                static __XLOG_SKIPFIRST_DONE: $crate::__private::AtomicBool =
                    $crate::__private::AtomicBool::new(false);
                if __XLOG_SKIPFIRST_DONE.load($crate::__private::Ordering::Relaxed)
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                        }
                    }
                }
                else
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            if $crate::__private::log::log_enabled!(target: __xlog_target, __xlog_lvl)
                                && $crate::__private::skipfirst_should_log(&__XLOG_SKIPFIRST_DONE)
                            {
                                $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                            }
                        }
                    }
                }
            }
        }
    };
    ($level:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
                && __xlog_lvl <= $crate::__private::log::max_level()
            {
                static __XLOG_SKIPFIRST_DONE: $crate::__private::AtomicBool =
                    $crate::__private::AtomicBool::new(false);
                if __XLOG_SKIPFIRST_DONE.load($crate::__private::Ordering::Relaxed)
                {
                    $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                }
                else if $crate::__private::log::log_enabled!(__xlog_lvl)
                    && $crate::__private::skipfirst_should_log(&__XLOG_SKIPFIRST_DONE)
                {
                    $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                }
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __xlog_throttle
{
    (target: $target:expr, $level:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
                && __xlog_lvl <= $crate::__private::log::max_level()
            {
                static __XLOG_THROTTLE_LAST_NS: $crate::__private::AtomicU64 =
                    $crate::__private::AtomicU64::new(0);
                let __xlog_period: u64 = $period_ms;
                if __xlog_period == 0
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                        }
                    }
                }
                else if let ::core::option::Option::Some(__xlog_hint) =
                    $crate::__private::throttle_precheck(&__XLOG_THROTTLE_LAST_NS, __xlog_period)
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            if $crate::__private::log::log_enabled!(target: __xlog_target, __xlog_lvl)
                                && $crate::__private::throttle_commit(
                                    &__XLOG_THROTTLE_LAST_NS,
                                    __xlog_hint,
                                    __xlog_period,
                                )
                            {
                                $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                            }
                        }
                    }
                }
            }
        }
    };
    ($level:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
                && __xlog_lvl <= $crate::__private::log::max_level()
            {
                static __XLOG_THROTTLE_LAST_NS: $crate::__private::AtomicU64 =
                    $crate::__private::AtomicU64::new(0);
                let __xlog_period: u64 = $period_ms;
                if __xlog_period == 0
                {
                    $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                }
                else if let ::core::option::Option::Some(__xlog_hint) =
                    $crate::__private::throttle_precheck(&__XLOG_THROTTLE_LAST_NS, __xlog_period)
                {
                    if $crate::__private::log::log_enabled!(__xlog_lvl)
                        && $crate::__private::throttle_commit(
                            &__XLOG_THROTTLE_LAST_NS,
                            __xlog_hint,
                            __xlog_period,
                        )
                    {
                        $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                    }
                }
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __xlog_skipfirst_throttle
{
    (target: $target:expr, $level:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
                && __xlog_lvl <= $crate::__private::log::max_level()
            {
                static __XLOG_SF_STATE: $crate::__private::AtomicU64 =
                    $crate::__private::AtomicU64::new(0);
                let __xlog_period: u64 = $period_ms;
                if __xlog_period == 0
                    && __XLOG_SF_STATE.load($crate::__private::Ordering::Relaxed)
                        != $crate::__private::STATE_UNSEEN
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                        }
                    }
                }
                else if let ::core::option::Option::Some(__xlog_hint) =
                    $crate::__private::skipfirst_throttle_precheck(&__XLOG_SF_STATE, __xlog_period)
                {
                    match $target
                    {
                        __xlog_target =>
                        {
                            let __xlog_target: &str = __xlog_target;
                            if $crate::__private::log::log_enabled!(target: __xlog_target, __xlog_lvl)
                                && $crate::__private::skipfirst_throttle_commit(
                                    &__XLOG_SF_STATE,
                                    __xlog_hint,
                                    __xlog_period,
                                )
                            {
                                $crate::__private::log::log!(target: __xlog_target, __xlog_lvl, $($arg)+);
                            }
                        }
                    }
                }
            }
        }
    };
    ($level:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_lvl = $level;
            if __xlog_lvl <= $crate::__private::log::STATIC_MAX_LEVEL
                && __xlog_lvl <= $crate::__private::log::max_level()
            {
                static __XLOG_SF_STATE: $crate::__private::AtomicU64 =
                    $crate::__private::AtomicU64::new(0);
                let __xlog_period: u64 = $period_ms;
                if __xlog_period == 0
                    && __XLOG_SF_STATE.load($crate::__private::Ordering::Relaxed)
                        != $crate::__private::STATE_UNSEEN
                {
                    $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                }
                else if let ::core::option::Option::Some(__xlog_hint) =
                    $crate::__private::skipfirst_throttle_precheck(&__XLOG_SF_STATE, __xlog_period)
                {
                    if $crate::__private::log::log_enabled!(__xlog_lvl)
                        && $crate::__private::skipfirst_throttle_commit(
                            &__XLOG_SF_STATE,
                            __xlog_hint,
                            __xlog_period,
                        )
                    {
                        $crate::__private::log::log!(__xlog_lvl, $($arg)+);
                    }
                }
            }
        }
    };
}

// =============================================================================
// TRACE
// =============================================================================

/// 以 `TRACE` 级别记录日志，仅在当前调用点首次命中时输出一次。
#[macro_export]
macro_rules! TRACE_ONCE
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_once!(target: $target, $crate::__private::log::Level::Trace, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_once!($crate::__private::log::Level::Trace, $($arg)+)
    };
}

/// 以 `TRACE` 级别记录日志，跳过当前调用点首次命中，输出第 2 次及以后的全部日志。
#[macro_export]
macro_rules! TRACE_SKIPFIRST
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!(target: $target, $crate::__private::log::Level::Trace, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!($crate::__private::log::Level::Trace, $($arg)+)
    };
}

/// 以 `TRACE` 级别限流记录日志（首参为 `u64` 毫秒间隔，同调用点每时间窗最多输出 1 次）。
#[macro_export]
macro_rules! TRACE_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!(target: $target, $crate::__private::log::Level::Trace, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!($crate::__private::log::Level::Trace, $period_ms, $($arg)+)
    };
}

/// 以 `TRACE` 级别跳过首次命中后按 `u64` 毫秒时间窗限流记录日志。
#[macro_export]
macro_rules! TRACE_SKIPFIRST_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!(target: $target, $crate::__private::log::Level::Trace, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!($crate::__private::log::Level::Trace, $period_ms, $($arg)+)
    };
}

// =============================================================================
// DEBUG
// =============================================================================

/// 以 `DEBUG` 级别记录日志，仅在当前调用点首次命中时输出一次。
#[macro_export]
macro_rules! DEBUG_ONCE
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_once!(target: $target, $crate::__private::log::Level::Debug, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_once!($crate::__private::log::Level::Debug, $($arg)+)
    };
}

/// 以 `DEBUG` 级别记录日志，跳过当前调用点首次命中，输出第 2 次及以后的全部日志。
#[macro_export]
macro_rules! DEBUG_SKIPFIRST
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!(target: $target, $crate::__private::log::Level::Debug, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!($crate::__private::log::Level::Debug, $($arg)+)
    };
}

/// 以 `DEBUG` 级别限流记录日志（首参为 `u64` 毫秒间隔，同调用点每时间窗最多输出 1 次）。
#[macro_export]
macro_rules! DEBUG_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!(target: $target, $crate::__private::log::Level::Debug, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!($crate::__private::log::Level::Debug, $period_ms, $($arg)+)
    };
}

/// 以 `DEBUG` 级别跳过首次命中后按 `u64` 毫秒时间窗限流记录日志。
#[macro_export]
macro_rules! DEBUG_SKIPFIRST_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!(target: $target, $crate::__private::log::Level::Debug, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!($crate::__private::log::Level::Debug, $period_ms, $($arg)+)
    };
}

// =============================================================================
// INFO
// =============================================================================

/// 以 `INFO` 级别记录日志，仅在当前调用点首次命中时输出一次。
#[macro_export]
macro_rules! INFO_ONCE
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_once!(target: $target, $crate::__private::log::Level::Info, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_once!($crate::__private::log::Level::Info, $($arg)+)
    };
}

/// 以 `INFO` 级别记录日志，跳过当前调用点首次命中，输出第 2 次及以后的全部日志。
#[macro_export]
macro_rules! INFO_SKIPFIRST
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!(target: $target, $crate::__private::log::Level::Info, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!($crate::__private::log::Level::Info, $($arg)+)
    };
}

/// 以 `INFO` 级别限流记录日志（首参为 `u64` 毫秒间隔，同调用点每时间窗最多输出 1 次）。
#[macro_export]
macro_rules! INFO_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!(target: $target, $crate::__private::log::Level::Info, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!($crate::__private::log::Level::Info, $period_ms, $($arg)+)
    };
}

/// 以 `INFO` 级别跳过首次命中后按 `u64` 毫秒时间窗限流记录日志。
#[macro_export]
macro_rules! INFO_SKIPFIRST_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!(target: $target, $crate::__private::log::Level::Info, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!($crate::__private::log::Level::Info, $period_ms, $($arg)+)
    };
}

// =============================================================================
// WARN
// =============================================================================

/// 以 `WARN` 级别记录日志，仅在当前调用点首次命中时输出一次。
#[macro_export]
macro_rules! WARN_ONCE
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_once!(target: $target, $crate::__private::log::Level::Warn, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_once!($crate::__private::log::Level::Warn, $($arg)+)
    };
}

/// 以 `WARN` 级别记录日志，跳过当前调用点首次命中，输出第 2 次及以后的全部日志。
#[macro_export]
macro_rules! WARN_SKIPFIRST
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!(target: $target, $crate::__private::log::Level::Warn, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!($crate::__private::log::Level::Warn, $($arg)+)
    };
}

/// 以 `WARN` 级别限流记录日志（首参为 `u64` 毫秒间隔，同调用点每时间窗最多输出 1 次）。
#[macro_export]
macro_rules! WARN_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!(target: $target, $crate::__private::log::Level::Warn, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!($crate::__private::log::Level::Warn, $period_ms, $($arg)+)
    };
}

/// 以 `WARN` 级别跳过首次命中后按 `u64` 毫秒时间窗限流记录日志。
#[macro_export]
macro_rules! WARN_SKIPFIRST_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!(target: $target, $crate::__private::log::Level::Warn, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!($crate::__private::log::Level::Warn, $period_ms, $($arg)+)
    };
}

// =============================================================================
// ERROR
// =============================================================================

/// 以 `ERROR` 级别记录日志，仅在当前调用点首次命中时输出一次。
#[macro_export]
macro_rules! ERROR_ONCE
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_once!(target: $target, $crate::__private::log::Level::Error, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_once!($crate::__private::log::Level::Error, $($arg)+)
    };
}

/// 以 `ERROR` 级别记录日志，跳过当前调用点首次命中，输出第 2 次及以后的全部日志。
#[macro_export]
macro_rules! ERROR_SKIPFIRST
{
    (target: $target:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!(target: $target, $crate::__private::log::Level::Error, $($arg)+)
    };
    ($($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst!($crate::__private::log::Level::Error, $($arg)+)
    };
}

/// 以 `ERROR` 级别限流记录日志（首参为 `u64` 毫秒间隔，同调用点每时间窗最多输出 1 次）。
#[macro_export]
macro_rules! ERROR_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!(target: $target, $crate::__private::log::Level::Error, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_throttle!($crate::__private::log::Level::Error, $period_ms, $($arg)+)
    };
}

/// 以 `ERROR` 级别跳过首次命中后按 `u64` 毫秒时间窗限流记录日志。
#[macro_export]
macro_rules! ERROR_SKIPFIRST_THROTTLE
{
    (target: $target:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!(target: $target, $crate::__private::log::Level::Error, $period_ms, $($arg)+)
    };
    ($period_ms:expr, $($arg:tt)+) =>
    {
        $crate::__xlog_skipfirst_throttle!($crate::__private::log::Level::Error, $period_ms, $($arg)+)
    };
}
