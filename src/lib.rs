#![allow(non_snake_case)] // 允许大驼峰库名与模块名（遵循工程既定命名规范）
//! 基于 `log` + `log4rs` 的 ROS2 风格分级与限频日志库（`Xlog-rust` / `Xlog`）。
//!
//! # 核心特性
//!
//! 1. **统一封装 `log4rs` 初始化、热重载与刷盘**：提供 [`init_config`]、[`init_raw_config`]、
//!    `init_from_yaml_str`（需启用默认 `yaml` feature）、[`init_file`]、[`init_file_with_deserializers`]，
//!    以及对应的 [`reload_config`]、[`reload_raw_config`]、`reload_from_yaml_str`（需启用 `yaml` feature）、[`reload_file`]、
//!    [`reload_file_with_deserializers`]、[`flush`]、[`is_initialized`]、[`handle`]，统一返回线程安全 [`LogResult`]；
//! 2. **完整对齐 ROS2 五大日志形态 × 五大日志级别（共 25 个全大写宏）**：
//!    - 基础日志：`TRACE!`、`DEBUG!`、`INFO!`、`WARN!`、`ERROR!`
//!    - 仅首次：`TRACE_ONCE!`、`DEBUG_ONCE!`、`INFO_ONCE!`、`WARN_ONCE!`、`ERROR_ONCE!`
//!    - 跳过首次：`TRACE_SKIPFIRST!`、`DEBUG_SKIPFIRST!`、`INFO_SKIPFIRST!`、`WARN_SKIPFIRST!`、`ERROR_SKIPFIRST!`
//!    - 限流（`u64` 毫秒）：`TRACE_THROTTLE!`、`DEBUG_THROTTLE!`、`INFO_THROTTLE!`、`WARN_THROTTLE!`、`ERROR_THROTTLE!`
//!    - 跳过首次 + 限流：`TRACE_SKIPFIRST_THROTTLE!`、`DEBUG_SKIPFIRST_THROTTLE!`、`INFO_SKIPFIRST_THROTTLE!`、`WARN_SKIPFIRST_THROTTLE!`、`ERROR_SKIPFIRST_THROTTLE!`
//! 3. **热路径零锁、零堆分配、极简指令体积、零外部 `log` 依赖泄露**：
//!    - 已触发 `*_ONCE!` 单条 `Relaxed` 读直接返回，完全跳过 `log4rs` 的 `ArcSwap` 与 `HashMap` 查找；
//!    - 限流窗口内两阶段预检短路，跳过 `log_enabled!`、`$target` 求值与格式化参数求值；
//!    - 单调时钟 `Instant` + 无锁 CAS：绝不受 SNTP 系统时钟步进影响，多线程并发严格不重打；
//!    - 全局仅共享 1 个 `OnceLock<Instant>`，每个限流/组合调用点仅占 8 字节 `AtomicU64`；
//!    - 下游工程只需依赖 `Xlog-rust`，无需在 `Cargo.toml` 中额外引入 `log`，且可在 `Proxy.rs` 中用**一条 `pub use Xlog::{...};`** 全部导出。

pub mod Init;
pub mod Macros;
pub mod Runtime;

/// 原始 5 个全大写基础日志宏（直接重导出自 `log`，保留精确调用点 `target`/`file`/`line`）。
pub use log::{debug as DEBUG, error as ERROR, info as INFO, trace as TRACE, warn as WARN};

/// 重导出 `log4rs` 初始化、热重载与刷盘 API 及配置类型。
#[cfg(feature = "yaml")]
pub use Init::{init_from_yaml_str, reload_from_yaml_str};
pub use Init::{
    Config, Deserializers, Handle, LogResult, RawConfig, flush, handle, init_config, init_file,
    init_file_with_deserializers, init_raw_config, is_initialized, reload_config, reload_file,
    reload_file_with_deserializers, reload_raw_config,
};

/// 供本库宏展开与多语言绑定使用的内部支撑模块（外部 Rust 业务代码不应直接依赖）。
#[doc(hidden)]
pub mod __private
{
    pub use crate::Runtime::{
        MIN_TIMESTAMP_NS, STATE_SKIPPED_FIRST, STATE_UNSEEN, once_should_log,
        once_u64_should_log, skipfirst_should_log, skipfirst_throttle_commit,
        skipfirst_throttle_precheck, skipfirst_throttle_should_log_now,
        skipfirst_throttle_state_should_log_now, skipfirst_u64_should_log, steady_now_ns,
        throttle_commit, throttle_precheck, throttle_should_log, throttle_should_log_now,
    };
    pub use log;
    pub use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
}
