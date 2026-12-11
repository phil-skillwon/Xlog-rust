# xlog-rs (`Xlog`)

基于 [`log`](https://crates.io/crates/log) 与 [`log4rs`](https://crates.io/crates/log4rs) 的 ROS2 风格分级与限频日志库，面向实时信号处理、嵌入式、机器人与高性能后端服务。

## 特性亮点

- **25 个全大写 ROS2 风格日志宏**（5 级别 × 5 形态，均支持普通写法与 `target: "..."`）：
  - 基础：`TRACE!`、`DEBUG!`、`INFO!`、`WARN!`、`ERROR!`
  - 仅首次：`*_ONCE!`
  - 跳过首次：`*_SKIPFIRST!`
  - 限流（`u64` 毫秒）：`*_THROTTLE!`
  - 跳过首次 + 限流：`*_SKIPFIRST_THROTTLE!`
- **热路径零锁、零堆分配、单调时钟限流**：
  - 级别优先短路：关闭级别零时钟查询、零原子写、零格式化参数求值，且不提前消耗 `ONCE`/`SKIPFIRST` 状态；
  - 基于单调时钟 `std::time::Instant` + 无锁 CAS：不受 SNTP 校时跳变干扰，多线程并发严格仅放行 1 线程；
  - 全局共享单个 `OnceLock<Instant>`，每个限流调用点仅占 8 字节静态 `AtomicU64`，同行多个宏互不干扰。
- **封装 `log4rs` 初始化**：提供 `init_raw_config`、`init_from_yaml_str`（默认 `yaml` feature 开启）、`init_file`、`init_file_with_deserializers`，统一返回标准线程安全 `LogResult`。
- **零侵入集成**：下游工程无需在 `Cargo.toml` 中额外引入 `log`，可在 `Proxy.rs` 中用单条 `pub use Xlog::{...};` 一次性重导出全部 25 个宏。

## 快速上手

在 `Cargo.toml` 中添加依赖：

```toml
[dependencies]
xlog-rs = "0.1"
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
    Ok(())
}
```

在带 `Proxy.rs` 的 Binary Crate 中，可用**一条 `pub use`** 统一导出全部 25 个宏：

```rust
pub use Xlog;
pub use Xlog::{
    DEBUG, DEBUG_ONCE, DEBUG_SKIPFIRST, DEBUG_SKIPFIRST_THROTTLE, DEBUG_THROTTLE,
    ERROR, ERROR_ONCE, ERROR_SKIPFIRST, ERROR_SKIPFIRST_THROTTLE, ERROR_THROTTLE,
    INFO, INFO_ONCE, INFO_SKIPFIRST, INFO_SKIPFIRST_THROTTLE, INFO_THROTTLE,
    TRACE, TRACE_ONCE, TRACE_SKIPFIRST, TRACE_SKIPFIRST_THROTTLE, TRACE_THROTTLE,
    WARN, WARN_ONCE, WARN_SKIPFIRST, WARN_SKIPFIRST_THROTTLE, WARN_THROTTLE,
};
```

## 运行示例与测试

```bash
cargo test --all-targets
cargo run --example BasicUsage
cargo clippy --all-targets -- -D warnings
```

## License

Dual-licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
