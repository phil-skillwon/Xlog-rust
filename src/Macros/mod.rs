//! ROS2 风格 20 个频率控制日志宏定义（5 级别 × 4 形态，全部直接 `#[macro_export]` 导出）。
//!
//! 每个宏均通过 `$crate::__private` 委托给全局共享单调时钟与无锁 CAS 判定，
//! 调用点仅需 1~8 字节局部静态状态且展开体积最小，同时无需下游工程在 `Cargo.toml` 中引入 `log`。

#[doc(hidden)]
#[macro_export]
macro_rules! __xlog_once
{
    (target: $target:expr, $level:expr, $($arg:tt)+) =>
    {
        {
            let __xlog_target: &str = $target;
            if $crate::__private::log::log_enabled!(target: __xlog_target, $level)
            {
                static __XLOG_ONCE_LOGGED: ::std::sync::atomic::AtomicBool =
                    ::std::sync::atomic::AtomicBool::new(false);
                if $crate::__private::once_should_log(&__XLOG_ONCE_LOGGED)
                {
                    $crate::__private::log::log!(target: __xlog_target, $level, $($arg)+);
                }
            }
        }
    };
    ($level:expr, $($arg:tt)+) =>
    {
        {
            if $crate::__private::log::log_enabled!($level)
            {
                static __XLOG_ONCE_LOGGED: ::std::sync::atomic::AtomicBool =
                    ::std::sync::atomic::AtomicBool::new(false);
                if $crate::__private::once_should_log(&__XLOG_ONCE_LOGGED)
                {
                    $crate::__private::log::log!($level, $($arg)+);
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
            let __xlog_target: &str = $target;
            if $crate::__private::log::log_enabled!(target: __xlog_target, $level)
            {
                static __XLOG_SKIPFIRST_DONE: ::std::sync::atomic::AtomicBool =
                    ::std::sync::atomic::AtomicBool::new(false);
                if $crate::__private::skipfirst_should_log(&__XLOG_SKIPFIRST_DONE)
                {
                    $crate::__private::log::log!(target: __xlog_target, $level, $($arg)+);
                }
            }
        }
    };
    ($level:expr, $($arg:tt)+) =>
    {
        {
            if $crate::__private::log::log_enabled!($level)
            {
                static __XLOG_SKIPFIRST_DONE: ::std::sync::atomic::AtomicBool =
                    ::std::sync::atomic::AtomicBool::new(false);
                if $crate::__private::skipfirst_should_log(&__XLOG_SKIPFIRST_DONE)
                {
                    $crate::__private::log::log!($level, $($arg)+);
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
            let __xlog_target: &str = $target;
            if $crate::__private::log::log_enabled!(target: __xlog_target, $level)
            {
                static __XLOG_THROTTLE_LAST_NS: ::std::sync::atomic::AtomicU64 =
                    ::std::sync::atomic::AtomicU64::new(0);
                if $crate::__private::throttle_should_log_now(&__XLOG_THROTTLE_LAST_NS, $period_ms)
                {
                    $crate::__private::log::log!(target: __xlog_target, $level, $($arg)+);
                }
            }
        }
    };
    ($level:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        {
            if $crate::__private::log::log_enabled!($level)
            {
                static __XLOG_THROTTLE_LAST_NS: ::std::sync::atomic::AtomicU64 =
                    ::std::sync::atomic::AtomicU64::new(0);
                if $crate::__private::throttle_should_log_now(&__XLOG_THROTTLE_LAST_NS, $period_ms)
                {
                    $crate::__private::log::log!($level, $($arg)+);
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
            let __xlog_target: &str = $target;
            if $crate::__private::log::log_enabled!(target: __xlog_target, $level)
            {
                static __XLOG_SF_DONE: ::std::sync::atomic::AtomicBool =
                    ::std::sync::atomic::AtomicBool::new(false);
                static __XLOG_SF_LAST_NS: ::std::sync::atomic::AtomicU64 =
                    ::std::sync::atomic::AtomicU64::new(0);
                if $crate::__private::skipfirst_throttle_should_log_now(
                    &__XLOG_SF_DONE,
                    &__XLOG_SF_LAST_NS,
                    $period_ms,
                )
                {
                    $crate::__private::log::log!(target: __xlog_target, $level, $($arg)+);
                }
            }
        }
    };
    ($level:expr, $period_ms:expr, $($arg:tt)+) =>
    {
        {
            if $crate::__private::log::log_enabled!($level)
            {
                static __XLOG_SF_DONE: ::std::sync::atomic::AtomicBool =
                    ::std::sync::atomic::AtomicBool::new(false);
                static __XLOG_SF_LAST_NS: ::std::sync::atomic::AtomicU64 =
                    ::std::sync::atomic::AtomicU64::new(0);
                if $crate::__private::skipfirst_throttle_should_log_now(
                    &__XLOG_SF_DONE,
                    &__XLOG_SF_LAST_NS,
                    $period_ms,
                )
                {
                    $crate::__private::log::log!($level, $($arg)+);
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
