# Xlog-rust (`Xlog`)

基于 [`log`](https://crates.io/crates/log) 与 [`log4rs`](https://crates.io/crates/log4rs) 的 ROS2 风格分级与限频日志库，面向实时信号处理、嵌入式、机器人与高性能后端服务，**单仓同时支持 Rust、C/C++（C-ABI）与 Python（`abi3` 离线 Wheel）**。

## 特性亮点

- **25 个全大写 ROS2 风格日志形态**（5 级别 × 5 形态，三端语义严格对齐）：
  - 基础：`TRACE`、`DEBUG`、`INFO`、`WARN`、`ERROR`
  - 仅首次：`*_ONCE`
  - 跳过首次：`*_SKIPFIRST`
  - 限流（`u64` 毫秒）：`*_THROTTLE`
  - 跳过首次 + 限流：`*_SKIPFIRST_THROTTLE`
- **热路径零锁、零堆分配、单调时钟限流**：
  - 级别优先短路：关闭级别零时钟查询、零原子写、零 `target`/参数求值，且不提前消耗 `ONCE`/`SKIPFIRST` 状态；
  - 已触发 `*_ONCE!` 单条 `Relaxed` 读直接短路（`~0.73 ns/op`），彻底跳过 `log4rs` 的 `ArcSwap` 与 `HashMap` 查找；
  - `*_THROTTLE!` 与 `*_SKIPFIRST_THROTTLE!` 均采用单 `AtomicU64`（8 字节）+ 两阶段预检，窗口期内短路跳过 `log_enabled!`；
  - 基于单调时钟 `std::time::Instant` + 无锁 CAS：绝不受 SNTP 校时跳变干扰，多线程并发严格仅放行 1 线程。
- **完整生命周期托管**：
  - 严格分离首次初始化（`init_file` / `init_from_yaml_str` / `init_raw_config` / `init_config`）与运行时原子热重载（`reload_file` / `reload_from_yaml_str` / `reload_raw_config` / `reload_config`），并提供 `flush()` 与 `is_initialized()`；
  - 内部托管全局 `log4rs::Handle`，彻底修复底层 `log4rs` 重复初始化失败污染 `max_level` 的问题。
- **多语言原生分发**：
  - **Rust**：根 crate `Xlog-rust`（库名 `Xlog`），零额外 FFI 依赖，下游无需引入 `log`；
  - **C/C++**：`bindings/c` 输出 `libXlog.so` / `libXlog.a` + `Xlog.h`（C99+/C++11+ 全量 25 个 ROS2 宏，默认短宏且支持 `XLOG_NO_SHORT_MACROS` 防冲突）+ 可选现代 C++ `Xlog.hpp` + `XlogConfig.cmake`；
  - **Python**：`bindings/python` 基于 PyO3 + `maturin` 输出 `abi3-py39` 离线 `.whl`（单个 Wheel 跨 Python 3.9–3.14+ 通用），支持 `import Xlog`、自动调用点识别（支持同行双调用）、显式 `key` / 原生门控句柄、惰性格式化与标准库 `XlogHandler` 桥接。

## 快速上手

### 1. Rust

在 `Cargo.toml` 中添加依赖：

```toml
[dependencies]
Xlog-rust = "0.1"
```

在代码中使用：

```rust
use Xlog::{
    DEBUG_SKIPFIRST_THROTTLE, ERROR_THROTTLE, INFO, INFO_ONCE, WARN_SKIPFIRST,
};

fn main() -> Xlog::LogResult
{
    Xlog::init_file("conf/LogConf.yaml")?;
    INFO!("logger initialized");

    for iter in 0..10
    {
        INFO_ONCE!("only printed on first hit: iter={iter}");
        WARN_SKIPFIRST!("printed on every hit except first: iter={iter}");
        ERROR_THROTTLE!(1000, "at most once per 1000ms: iter={iter}");
        DEBUG_SKIPFIRST_THROTTLE!(1000, "skip first, then throttle 1000ms: iter={iter}");
    }

    // 可选：log4rs 内置 console/file/rolling_file 每条写入自动刷盘，可省略；
    // 若通过 init_config / Deserializers 接入自定义缓冲或异步 appender，建议退出前调用。
    Xlog::flush();
    Ok(())
}
```

### 2. C / C++

```c
#include "Xlog.h"

int main(void) {
    if (!xlog_init_file("conf/LogConf.yaml")) {
        fprintf(stderr, "init failed: %s\n", xlog_last_error());
        return 1;
    }
    INFO("hello from C: %d", 42);
    for (int i = 0; i < 100; ++i) {
        INFO_ONCE("first hit only: %d", i);
        WARN_THROTTLE(1000, "throttled: %d", i);
    }
    xlog_flush(); /* 可选：仅自定义缓冲/异步 appender 退出前需要，内置 file/console 可省略 */
    return 0;
}
```

> 若与 `<windows.h>` 或第三方库（如 glog/OpenCV）的 `ERROR`/`INFO` 宏冲突，请在 `#include "Xlog.h"` 前定义 `#define XLOG_NO_SHORT_MACROS`，改用 `XLOG_INFO`、`XLOG_ERROR_THROTTLE` 等安全前缀宏。C++ 工程可额外 `#include "Xlog.hpp"` 使用 `Xlog::FlushGuard` 与 `std::string_view` / C++20 `std::format` 封装。

### 3. Python

离线安装生成的 `abi3` Wheel：

```bash
pip install --no-index --find-links dist/python Xlog
```

```python
import Xlog

Xlog.init_file("conf/LogConf.yaml")
Xlog.info("logger initialized: %s", Xlog.__version__)

for i in range(100):
    Xlog.info_once("first hit only: %d", i)
    Xlog.warn_skipfirst("skip first: %d", i)
    Xlog.error_throttle(1000, "throttled: %d", i)
    Xlog.debug_skipfirst_throttle(1000, "skipfirst+throttle: %d", i)

Xlog.flush()  # 可选：仅自定义缓冲/异步 appender 退出前需要，内置 file/console 可省略
```

## 构建、测试与一键离线打包

```bash
# 仅测试 Rust 核心
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo bench --bench HotPathBench

# 一键构建并验证 Rust + C/C++ (libXlog.so/a + Xlog.h/hpp) + Python 离线 Wheel
./scripts/build_dist.sh --verify
```

## 设计与审计文档

详细架构、BUG 修复记录、性能优化实测报告与多语言打包指南请见 `doc/` 目录：

- [doc/architecture/01-CoreArchitecture.md](doc/architecture/01-CoreArchitecture.md)
- [doc/architecture/02-MultiLangArchitecture.md](doc/architecture/02-MultiLangArchitecture.md)
- [doc/audit/01-BugAuditAndFix.md](doc/audit/01-BugAuditAndFix.md)
- [doc/audit/02-PerformanceOptimization.md](doc/audit/02-PerformanceOptimization.md)
- [doc/bindings/01-C-ABI-Design.md](doc/bindings/01-C-ABI-Design.md)
- [doc/bindings/02-Python-Wheel-Design.md](doc/bindings/02-Python-Wheel-Design.md)
- [doc/guides/01-BuildAndOfflinePackaging.md](doc/guides/01-BuildAndOfflinePackaging.md)

## License

Dual-licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
