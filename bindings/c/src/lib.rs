#![allow(non_snake_case)]
//! C/C++ C-ABI 导出层（`libXlog.so` / `libXlog.a` / `Xlog.dll` / `Xlog.lib`）。
//!
//! # 安全边界保障
//! 1. **永不跨 FFI panic unwind**：所有导出入口均受 `catch_unwind` 保护，且 TLS 错误槽使用
//!    `try_with` 避免进程退出 / C++ 静态对象析构期触发 `AccessError` panic；
//! 2. **严格指针与对齐校验**：所有 `const char*` 容忍 `NULL` 与非 UTF-8 字节序列；
//!    所有原子状态指针校验非空且满足 `align_of::<AtomicU64>()`；
//! 3. **热路径零冗余查表**：
//!    - 提供两阶段 `precheck` / `commit` 原语，使 `*_TARGET` 宏在 `ONCE` 已触发或 `THROTTLE` 窗口期内
//!      完全跳过 `(target)` 表达式求值与 `log4rs` 查表；
//!    - `xlog_log_raw` 不再重复调用 `logger.enabled(&meta)`（避免 3× `ArcSwap` 查找），直接交由 `log4rs::Logger::log` 判定。

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{self, AssertUnwindSafe};
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};

use Xlog::__private::log::{self, Level, Metadata};
use Xlog::Runtime::{
    STATE_UNSEEN, once_u64_should_log, skipfirst_throttle_commit, skipfirst_throttle_precheck,
    skipfirst_u64_should_log, throttle_commit, throttle_precheck,
};

const DEFAULT_TARGET: &str = "Xlog";
static VERSION_CSTR: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();
static EMPTY_CSTR: &[u8] = b"\0";

/// 两阶段预检哨兵：`UINT64_MAX` 表示被限流/级别拦截，调用方应立即短路。
const PRECHECK_SUPPRESSED: u64 = u64::MAX;

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::new("").unwrap_or_default());
}

fn set_last_error(msg: impl AsRef<str>)
{
    let cleaned = msg.as_ref().replace('\0', " ");
    let cstr = CString::new(cleaned).unwrap_or_default();
    let _ = LAST_ERROR.try_with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
        {
            *guard = cstr;
        }
    });
}

fn clear_last_error()
{
    let _ = LAST_ERROR.try_with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && !guard.as_bytes().is_empty()
        {
            *guard = CString::new("").unwrap_or_default();
        }
    });
}

#[inline]
fn level_from_i32(level: i32) -> Option<Level>
{
    match level
    {
        1 => Some(Level::Error),
        2 => Some(Level::Warn),
        3 => Some(Level::Info),
        4 => Some(Level::Debug),
        5 => Some(Level::Trace),
        _ => None,
    }
}

/// 将可空 C 字符串转换为借用或有损修复的 UTF-8 字符串（`NULL` 返回 `None`）。
unsafe fn cstr_to_cow<'a>(ptr: *const c_char) -> Option<std::borrow::Cow<'a, str>>
{
    if ptr.is_null()
    {
        return None;
    }
    Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy())
}

#[inline]
unsafe fn state_as_atomic<'a>(state: *mut u64) -> Option<&'a AtomicU64>
{
    if state.is_null() || !(state as usize).is_multiple_of(std::mem::align_of::<AtomicU64>())
    {
        return None;
    }
    Some(unsafe { AtomicU64::from_ptr(state) })
}

#[inline]
fn is_target_enabled(level: Level, target: *const c_char) -> bool
{
    if level > log::STATIC_MAX_LEVEL || level > log::max_level()
    {
        return false;
    }
    let target_cow = unsafe { cstr_to_cow(target) };
    let target_str = target_cow.as_deref().unwrap_or(DEFAULT_TARGET);
    let meta = Metadata::builder().level(level).target(target_str).build();
    log::logger().enabled(&meta)
}

fn run_bool_ffi<F>(f: F) -> bool
where F: FnOnce() -> Result<(), String>
{
    match panic::catch_unwind(AssertUnwindSafe(f))
    {
        Ok(Ok(())) =>
        {
            clear_last_error();
            true
        }
        Ok(Err(err)) =>
        {
            set_last_error(err);
            false
        }
        Err(_) =>
        {
            set_last_error("Xlog internal panic caught at C-ABI boundary");
            false
        }
    }
}

#[inline]
fn catch_bool<F>(f: F) -> bool
where F: FnOnce() -> bool
{
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(false)
}

#[inline]
fn catch_u64<F>(default_val: u64, f: F) -> u64
where F: FnOnce() -> u64
{
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(default_val)
}

/// 返回库版本字符串（静态生命周期，永不为 `NULL`）。
#[unsafe(no_mangle)]
pub extern "C" fn xlog_version() -> *const c_char
{
    VERSION_CSTR.as_ptr().cast::<c_char>()
}

/// 返回当前线程最近一次失败调用的错误描述（以 `\0` 结尾，无错误或线程析构期为空串 `""`，永不为 `NULL`）。
/// 返回指针在下一次同线程调用 `xlog_init*` / `xlog_reload*` 或线程退出前保持有效。
#[unsafe(no_mangle)]
pub extern "C" fn xlog_last_error() -> *const c_char
{
    LAST_ERROR
        .try_with(|slot| {
            slot.try_borrow()
                .map(|g| g.as_ptr())
                .unwrap_or_else(|_| EMPTY_CSTR.as_ptr().cast::<c_char>())
        })
        .unwrap_or_else(|_| EMPTY_CSTR.as_ptr().cast::<c_char>())
}

/// 从配置文件首次初始化 `Xlog`（与 `xlog_init_file` 等价，兼容精简命名习惯）。
///
/// # Safety
/// 若 `conf_file` 非空，必须指向有效的以 `\0` 结尾的 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_init(conf_file: *const c_char) -> bool
{
    unsafe { xlog_init_file(conf_file) }
}

/// 从配置文件首次初始化 `Xlog`。
///
/// # Safety
/// 若 `conf_file` 非空，必须指向有效的以 `\0` 结尾的 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_init_file(conf_file: *const c_char) -> bool
{
    run_bool_ffi(|| {
        let Some(path) = (unsafe { cstr_to_cow(conf_file) })
        else
        {
            return Err("conf_file pointer is NULL".to_owned());
        };
        Xlog::init_file(path.as_ref()).map_err(|e| e.to_string())
    })
}

/// 从 YAML 字符串首次初始化 `Xlog`。
///
/// # Safety
/// 若 `conf_str` 非空，必须指向有效的以 `\0` 结尾的 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_init_str(conf_str: *const c_char) -> bool
{
    run_bool_ffi(|| {
        let Some(yaml) = (unsafe { cstr_to_cow(conf_str) })
        else
        {
            return Err("conf_str pointer is NULL".to_owned());
        };
        Xlog::init_from_yaml_str(yaml.as_ref()).map_err(|e| e.to_string())
    })
}

/// 运行时从配置文件原子热重载 `Xlog` 配置。
///
/// # Safety
/// 若 `conf_file` 非空，必须指向有效的以 `\0` 结尾的 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_reload_file(conf_file: *const c_char) -> bool
{
    run_bool_ffi(|| {
        let Some(path) = (unsafe { cstr_to_cow(conf_file) })
        else
        {
            return Err("conf_file pointer is NULL".to_owned());
        };
        Xlog::reload_file(path.as_ref()).map_err(|e| e.to_string())
    })
}

/// 运行时从 YAML 字符串原子热重载 `Xlog` 配置。
///
/// # Safety
/// 若 `conf_str` 非空，必须指向有效的以 `\0` 结尾的 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_reload_str(conf_str: *const c_char) -> bool
{
    run_bool_ffi(|| {
        let Some(yaml) = (unsafe { cstr_to_cow(conf_str) })
        else
        {
            return Err("conf_str pointer is NULL".to_owned());
        };
        Xlog::reload_from_yaml_str(yaml.as_ref()).map_err(|e| e.to_string())
    })
}

/// 刷新所有 appender 缓冲区。
#[unsafe(no_mangle)]
pub extern "C" fn xlog_flush()
{
    let _ = panic::catch_unwind(Xlog::flush);
}

/// 查询 `Xlog` 是否已初始化。
#[unsafe(no_mangle)]
pub extern "C" fn xlog_is_initialized() -> bool
{
    Xlog::is_initialized()
}

/// 极速全局最大级别预检（仅 1 次原子读，供 C 宏在求值 `target` 前短路）。
#[unsafe(no_mangle)]
pub extern "C" fn xlog_max_level_allows(level: i32) -> bool
{
    match level_from_i32(level)
    {
        Some(lvl) => lvl <= log::STATIC_MAX_LEVEL && lvl <= log::max_level(),
        None => false,
    }
}

/// 判断给定级别与可选 `target`（`NULL` 使用默认 `"Xlog"`）当前是否允许输出。
///
/// # Safety
/// 若 `target` 非空，必须指向有效的以 `\0` 结尾的 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_is_enabled(level: i32, target: *const c_char) -> bool
{
    catch_bool(|| {
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        is_target_enabled(lvl, target)
    })
}

/// `ONCE` 只读预检（供 `*_TARGET` 宏在求值 `target` 前短路：已触发或级别关闭直接返回 `false`）。
///
/// # Safety
/// `state` 必须指向**可写**、8 字节对齐且仅由本库原子读写访问的 `uint64_t`
/// （在非 LPAE 的 ARMv7 上 64 位原子读可能触发 `ldrexd`/`strexd`，不可传入只读内存）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_once_precheck(state: *mut u64, level: i32) -> bool
{
    let Some(atomic) = (unsafe { state_as_atomic(state) })
    else
    {
        return false;
    };
    if atomic.load(Ordering::Relaxed) != STATE_UNSEEN
    {
        return false;
    }
    match level_from_i32(level)
    {
        Some(lvl) => lvl <= log::STATIC_MAX_LEVEL && lvl <= log::max_level(),
        None => false,
    }
}

/// `ONCE` 判定：已触发后直接 1 次 Relaxed 读返回 `false`；首次且级别开启时严格放行 1 线程。
///
/// # Safety
/// `state` 必须指向 8 字节对齐且仅由本库原子读写访问的 `uint64_t`；若 `target` 非空须为有效 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_once_should_log(
    state: *mut u64,
    level: i32,
    target: *const c_char,
) -> bool
{
    catch_bool(|| {
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return false;
        };
        if atomic.load(Ordering::Relaxed) != STATE_UNSEEN
        {
            return false;
        }
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        if !is_target_enabled(lvl, target)
        {
            return false;
        }
        once_u64_should_log(atomic)
    })
}

/// `SKIPFIRST` 判定：首次在开启状态下跳过，第 2 次及以后按级别放行。
///
/// # Safety
/// `state` 必须指向 8 字节对齐且仅由本库原子读写访问的 `uint64_t`；若 `target` 非空须为有效 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_skipfirst_should_log(
    state: *mut u64,
    level: i32,
    target: *const c_char,
) -> bool
{
    catch_bool(|| {
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return false;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        if !is_target_enabled(lvl, target)
        {
            return false;
        }
        skipfirst_u64_should_log(atomic)
    })
}

/// `THROTTLE` 只读预检（供 `*_TARGET` 宏在求值 `target` 前短路）：
/// 返回 `UINT64_MAX` 表示被全局级别或限流窗口拦截；否则返回供 [`xlog_throttle_commit`] 使用的时间戳提示。
///
/// # Safety
/// `state` 必须指向**可写**、8 字节对齐且仅由本库原子读写访问的 `uint64_t`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_throttle_precheck(
    state: *mut u64,
    level: i32,
    period_ms: u64,
) -> u64
{
    catch_u64(PRECHECK_SUPPRESSED, || {
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return PRECHECK_SUPPRESSED;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return PRECHECK_SUPPRESSED;
        };
        if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
        {
            return PRECHECK_SUPPRESSED;
        }
        if period_ms == 0
        {
            return STATE_UNSEEN;
        }
        throttle_precheck(atomic, period_ms).unwrap_or(PRECHECK_SUPPRESSED)
    })
}

/// `THROTTLE` 两阶段提交（仅在 `xlog_throttle_precheck != UINT64_MAX` 后调用）。
///
/// # Safety
/// `state` 必须指向 8 字节对齐且仅由本库原子读写访问的 `uint64_t`；若 `target` 非空须为有效 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_throttle_commit(
    state: *mut u64,
    level: i32,
    target: *const c_char,
    hint: u64,
    period_ms: u64,
) -> bool
{
    catch_bool(|| {
        if hint == PRECHECK_SUPPRESSED
        {
            return false;
        }
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return false;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        if !is_target_enabled(lvl, target)
        {
            return false;
        }
        if period_ms == 0
        {
            return true;
        }
        throttle_commit(atomic, hint, period_ms)
    })
}

/// `THROTTLE` 一步判定（两阶段无 `ArcSwap` 短路 + 无锁单调时钟 CAS）。
///
/// # Safety
/// `state` 必须指向 8 字节对齐且仅由本库原子读写访问的 `uint64_t`；若 `target` 非空须为有效 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_throttle_should_log(
    state: *mut u64,
    level: i32,
    target: *const c_char,
    period_ms: u64,
) -> bool
{
    catch_bool(|| {
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return false;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
        {
            return false;
        }
        if period_ms == 0
        {
            return is_target_enabled(lvl, target);
        }
        let Some(hint) = throttle_precheck(atomic, period_ms)
        else
        {
            return false;
        };
        if !is_target_enabled(lvl, target)
        {
            return false;
        }
        throttle_commit(atomic, hint, period_ms)
    })
}

/// `SKIPFIRST_THROTTLE` 只读预检（供 `*_TARGET` 宏在求值 `target` 前短路）：
/// 返回 `UINT64_MAX` 表示被拦截；否则返回供 [`xlog_skipfirst_throttle_commit`] 使用的提示值。
///
/// # Safety
/// `state` 必须指向**可写**、8 字节对齐且仅由本库原子读写访问的 `uint64_t`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_skipfirst_throttle_precheck(
    state: *mut u64,
    level: i32,
    period_ms: u64,
) -> u64
{
    catch_u64(PRECHECK_SUPPRESSED, || {
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return PRECHECK_SUPPRESSED;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return PRECHECK_SUPPRESSED;
        };
        if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
        {
            return PRECHECK_SUPPRESSED;
        }
        skipfirst_throttle_precheck(atomic, period_ms).unwrap_or(PRECHECK_SUPPRESSED)
    })
}

/// `SKIPFIRST_THROTTLE` 两阶段提交（仅在 `xlog_skipfirst_throttle_precheck != UINT64_MAX` 后调用）。
///
/// # Safety
/// `state` 必须指向 8 字节对齐且仅由本库原子读写访问的 `uint64_t`；若 `target` 非空须为有效 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_skipfirst_throttle_commit(
    state: *mut u64,
    level: i32,
    target: *const c_char,
    hint: u64,
    period_ms: u64,
) -> bool
{
    catch_bool(|| {
        if hint == PRECHECK_SUPPRESSED
        {
            return false;
        }
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return false;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        if !is_target_enabled(lvl, target)
        {
            return false;
        }
        skipfirst_throttle_commit(atomic, hint, period_ms)
    })
}

/// `SKIPFIRST_THROTTLE` 一步判定（单 `AtomicU64` 状态机 + 两阶段无 `ArcSwap` 短路）。
///
/// # Safety
/// `state` 必须指向 8 字节对齐且仅由本库原子读写访问的 `uint64_t`；若 `target` 非空须为有效 C 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_skipfirst_throttle_should_log(
    state: *mut u64,
    level: i32,
    target: *const c_char,
    period_ms: u64,
) -> bool
{
    catch_bool(|| {
        let Some(atomic) = (unsafe { state_as_atomic(state) })
        else
        {
            return false;
        };
        let Some(lvl) = level_from_i32(level)
        else
        {
            return false;
        };
        if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
        {
            return false;
        }
        let Some(hint) = skipfirst_throttle_precheck(atomic, period_ms)
        else
        {
            return false;
        };
        if !is_target_enabled(lvl, target)
        {
            return false;
        }
        skipfirst_throttle_commit(atomic, hint, period_ms)
    })
}

/// 将已格式化的日志消息写入 `log4rs`（支持附带精确的 `target`、`file`、`line` 元数据）。
///
/// - `msg_len == usize::MAX` 时自动按以 `\0` 结尾的 C 字符串读取；
/// - 否则直接按 `(msg, msg_len)` 切片读取，避免多余 `strlen`；
/// - 直接委托 `log::logger().log(...)`（`log4rs::Logger::log` 内部已做级别与 target 判定，
///   避免在发射热路径上多做一次冗余 `ArcSwap` + `HashMap` 查找）。
///
/// # Safety
/// 非空的 `target`、`file` 须为有效以 `\0` 结尾的 C 字符串；当 `msg` 非空且 `msg_len != usize::MAX` 时，
/// `msg` 至少须可读 `msg_len` 字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xlog_log_raw(
    level: i32,
    target: *const c_char,
    file: *const c_char,
    line: u32,
    msg: *const c_char,
    msg_len: usize,
)
{
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        let Some(lvl) = level_from_i32(level)
        else
        {
            return;
        };
        if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
        {
            return;
        }
        let target_cow = unsafe { cstr_to_cow(target) };
        let target_str = target_cow.as_deref().unwrap_or(DEFAULT_TARGET);
        let file_cow = unsafe { cstr_to_cow(file) };
        let msg_cow = if msg.is_null() || msg_len == 0
        {
            std::borrow::Cow::Borrowed("")
        }
        else if msg_len == usize::MAX
        {
            unsafe { CStr::from_ptr(msg) }.to_string_lossy()
        }
        else if msg_len > isize::MAX as usize
        {
            // 防御 32 位（如 armv7）或 64 位下误将负数强转为 size_t 引发 slice::from_raw_parts UB
            return;
        }
        else
        {
            let bytes = unsafe { slice::from_raw_parts(msg.cast::<u8>(), msg_len) };
            String::from_utf8_lossy(bytes)
        };

        let meta = Metadata::builder().level(lvl).target(target_str).build();
        let line_opt = if line == 0 { None } else { Some(line) };
        log::logger().log(
            &log::Record::builder()
                .metadata(meta)
                .args(format_args!("{msg_cow}"))
                .module_path(Some(target_str))
                .file(file_cow.as_deref())
                .line(line_opt)
                .build(),
        );
    }));
}
