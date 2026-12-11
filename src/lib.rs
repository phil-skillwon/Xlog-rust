#![allow(non_snake_case)] // 允许大驼峰库名与模块名（遵循 Rust命名规范）
//! 基于 `log` + `log4rs` 的 ROS2 风格分级与限频日志库（`xlog-rs` / `Xlog`）。
//!
//! # 核心特性
//!
//! 1. **统一封装 `log4rs` 初始化**：提供 [`init_raw_config`]、[`init_from_yaml_str`]（需启用默认 `yaml` feature）、
//!    [`init_file`] 与 [`init_file_with_deserializers`]，统一返回标准线程安全 [`LogResult`]；
//! 2. **完整对齐 ROS2 五大日志形态 × 五大日志级别（共 25 个全大写宏）**：
//!    - 基础日志：`TRACE!`、`DEBUG!`、`INFO!`、`WARN!`、`ERROR!`
//!    - 仅首次：`TRACE_ONCE!`、`DEBUG_ONCE!`、`INFO_ONCE!`、`WARN_ONCE!`、`ERROR_ONCE!`
//!    - 跳过首次：`TRACE_SKIPFIRST!`、`DEBUG_SKIPFIRST!`、`INFO_SKIPFIRST!`、`WARN_SKIPFIRST!`、`ERROR_SKIPFIRST!`
//!    - 限流（`u64` 毫秒）：`TRACE_THROTTLE!`、`DEBUG_THROTTLE!`、`INFO_THROTTLE!`、`WARN_THROTTLE!`、`ERROR_THROTTLE!`
//!    - 跳过首次 + 限流：`TRACE_SKIPFIRST_THROTTLE!`、`DEBUG_SKIPFIRST_THROTTLE!`、`INFO_SKIPFIRST_THROTTLE!`、`WARN_SKIPFIRST_THROTTLE!`、`ERROR_SKIPFIRST_THROTTLE!`
//! 3. **热路径零锁、零堆分配、零外部 `log` 依赖泄露**：
//!    - 级别优先短路：未开启级别零时间查询、零原子写、零参数求值，且不会在关闭期提前消耗 `ONCE`/`SKIPFIRST` 状态；
//!    - 单调时钟 `Instant` + 无锁 CAS：绝不受 SNTP 系统时钟步进影响，多线程并发严格不重打；
//!    - 全局仅共享 1 个 `OnceLock<Instant>`，每个限流调用点仅占 8 字节 `AtomicU64`；
//!    - 下游工程只需依赖 `xlog-rs`，无需在 `Cargo.toml` 中额外引入 `log`，且可在 `Proxy.rs` 中用**一条 `pub use Xlog::{...};`** 全部导出。

pub mod Init;
pub mod Macros;
pub mod Runtime;

/// 原始 5 个全大写基础日志宏（直接重导出自 `log`，保留精确调用点 `target`/`file`/`line`）。
pub use log::{debug as DEBUG, error as ERROR, info as INFO, trace as TRACE, warn as WARN};

/// 重导出 `log4rs` 初始化所需配置类型。
pub use Init::{Deserializers, LogResult, RawConfig};
#[cfg(feature = "yaml")]
pub use Init::init_from_yaml_str;
pub use Init::{init_file, init_file_with_deserializers, init_raw_config};

/// 供本库宏展开使用的内部支撑模块（外部业务代码不应直接依赖）。
#[doc(hidden)]
pub mod __private
{
    pub use log;
    pub use crate::Runtime::{
        once_should_log, skipfirst_should_log, skipfirst_throttle_should_log_now,
        steady_now_ns, throttle_should_log, throttle_should_log_now,
    };
}
