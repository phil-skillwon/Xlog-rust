# Xlog-rust 核心架构设计文档

> 适用版本：`Xlog-rust v0.1.0`（Rust 库名 `Xlog`，Edition 2024，MSRV `1.88`）

---

## 1. 设计目标与适用场景

`Xlog-rust` 面向**实时信号处理、嵌入式控制、机器人（ROS2 习惯迁移）与高并发后端服务**，在标准 `log` 门面与 `log4rs` 日志后端之上提供：

1. **完整对齐 ROS2 的 25 个全大写分级/限频日志宏**（5 级别 × 5 形态）；
2. **热路径零锁、零堆分配、零冗余查询**：关闭级别、已触发 `ONCE`、限流窗口内均在纳秒级短路；
3. **单调时钟 + 无锁 CAS 严格并发语义**：不受 NTP/SNTP 系统墙上时钟跳变影响，多线程同窗并发严格只放行 1 个线程；
4. **生命周期安全托管**：严格分离 `init_*` 与 `reload_*`，内置 `log4rs::Handle` 托管、刷盘 `flush()` 与 `refresh_rate` 世代隔离；
5. **下游零依赖泄露**：业务 Crate 只需依赖 `Xlog-rust`，无需在 `Cargo.toml` 中引入 `log`。

---

## 2. 模块划分与依赖关系

```mermaid
flowchart TD
    Caller["业务代码 / bindings/c / bindings/python"]
    Lib["src/lib.rs (Xlog 门面与 __private 支撑)"]
    Macros["src/Macros/mod.rs (20 个限频宏 + 重导出 5 个基础宏)"]
    Runtime["src/Runtime/mod.rs (单调时钟 + 无锁状态机原语)"]
    Init["src/Init/mod.rs (log4rs 初始化 / 热重载 / 刷盘 / Handle 托管)"]
    LogFacade["log 0.4 (全局 max_level 与 &'static dyn Log)"]
    Log4rs["log4rs 1.4 (ArcSwap<SharedLogger> + Appenders/Encoders/Filters)"]

    Caller --> Lib
    Lib --> Macros
    Lib --> Runtime
    Lib --> Init
    Macros --> Runtime
    Macros --> LogFacade
    Init --> Log4rs
    Log4rs --> LogFacade
```

| 模块路径 | 核心职责 | 公开导出 |
| :--- | :--- | :--- |
| `src/lib.rs` | 门面重导出、隐藏 `__private` 宏展开支撑层 | `TRACE!`..`ERROR!`、全部 20 个频率宏、`init_*` / `reload_*` / `flush` |
| `src/Runtime/mod.rs` | 全局共享单调时钟源 `PROCESS_START` 与全部无锁原子判定原语 | `steady_now_ns`、`once_*`、`skipfirst_*`、`throttle_*`、`skipfirst_throttle_*` |
| `src/Macros/mod.rs` | 4 个内部实现宏 + 20 个公开 ROS2 限频宏 | `*_ONCE!`、`*_SKIPFIRST!`、`*_THROTTLE!`、`*_SKIPFIRST_THROTTLE!` |
| `src/Init/mod.rs` | `log4rs` 严格配置解析、`Handle` 托管、原子热重载与刷盘 | `init_config` / `init_raw_config` / `init_from_yaml_str` / `init_file*`、`reload_*`、`flush`、`is_initialized`、`handle` |

---

## 3. 单调时钟与单原子无锁状态机设计

### 3.1 全局单调时钟源

- 全局仅维护 **1 个** `static PROCESS_START: OnceLock<Instant>`，首次需要限流计时时惰性初始化（初始化慢路径标记 `#[cold] #[inline(never)]`，避免污染调用点指令缓存）。
- `steady_now_ns() -> u64` 采用纯 `u64` 饱和算术计算自 `PROCESS_START` 起的单调纳秒偏移，返回值严格保证 `>= MIN_TIMESTAMP_NS (2)`：
  - 避免 32 位/ARM 嵌入式平台上的 `u128` 乘法；
  - `u64` 纳秒跨度约 **584.9 年**，单进程生命周期内绝不回绕；
  - 保留数值 `0` 与 `1` 作为状态机哨兵。

### 3.2 统一单 `AtomicU64` 状态编码

所有限流及跨语言调用点均可统一压缩至 **1 个 8 字节 `AtomicU64`**，保证单缓存行与严格线性化：

```mermaid
stateDiagram-v2
    [*] --> UNSEEN : 初始值 = 0
    UNSEEN --> SKIPPED_FIRST : SKIPFIRST_THROTTLE 首次命中<br/>CAS(0 -> 1), 返回 false
    UNSEEN --> LOGGED_TS : THROTTLE 首次命中<br/>CAS(0 -> now >= 2), 返回 true
    SKIPPED_FIRST --> LOGGED_TS : 第 2 次命中<br/>CAS(1 -> now >= 2), 返回 true
    LOGGED_TS --> LOGGED_TS : now - prev >= interval_ns<br/>CAS(prev -> now), 返回 true
    LOGGED_TS --> LOGGED_TS : now - prev < interval_ns<br/>只读短路, 返回 false
```

各形态的内存占用与状态流转如下：

| 日志形态 | 每调用点静态状态 | 字节数 | 状态含义 | 并发保证 |
| :--- | :--- | :---: | :--- | :--- |
| `*_ONCE!` | `AtomicBool`（C/Py 侧为 `AtomicU64`） | 1 B | `false`: 未输出；`true`: 已输出 | `swap(true, AcqRel)` 严格放行 1 线程 |
| `*_SKIPFIRST!` | `AtomicBool`（C/Py 侧为 `AtomicU64`） | 1 B | `false`: 未跳过首次；`true`: 已跳过首次 | 首次 `swap` 严格仅 1 线程返回 `false`，其余全放行 |
| `*_THROTTLE!` | `AtomicU64` | 8 B | `0`: 未输出；`>= 2`: 上次输出单调纳秒戳 | 无锁 CAS 严格每窗口放行 1 线程；`period_ms == 0` 跳过限流（纯函数使用 `fetch_max` 防时间戳倒退） |
| `*_SKIPFIRST_THROTTLE!` | `AtomicU64` | 8 B | `0`: 未命中；`1`: 已跳过首次；`>= 2`: 上次输出戳 | 单原子线性化：`0 -> 1` 严格 1 线程跳过，`1 -> now` 严格 1 线程输出 |

---

## 4. 两阶段预检宏展开架构

`log4rs::Logger::enabled(&self, metadata)` 每次调用都会执行 `ArcSwap::load()` 与按 `"::"` 切分的 `FnvHashMap` 路径查找（单次约 `70~140 ns`）。因此 `src/Macros/mod.rs` 对四类宏采用**分级短路 + 两阶段预检**展开策略：

1. **`*_ONCE!`**：
   - **第 1 步**：`!__XLOG_ONCE_LOGGED.load(Relaxed)` —— 已触发后 1 条指令直接退出（`~0.73 ns`），完全不碰 `log_enabled!`、`$target` 与参数；
   - **第 2 步**：`lvl <= STATIC_MAX_LEVEL && lvl <= max_level()` —— 全局级别关闭时立即退出，不消耗首次机会；
   - **第 3 步**：`match $target` 求值目标 -> `log_enabled!` -> `once_should_log`（冷路径）-> `log::log!`。

2. **`*_SKIPFIRST!`**：
   - 全局级别开启后，若 `__XLOG_SKIPFIRST_DONE.load(Relaxed)` 已为 `true`，直接进入 `log::log!`，彻底消除第 2 次及以后每次都做双重 `log_enabled!` + `log!` 的 2× 冗余开销；
   - 仅当尚未跳过首次时走 `log_enabled!` + `skipfirst_should_log`，保证级别关闭期绝不提前消耗首次跳过。

3. **`*_THROTTLE!` & `*_SKIPFIRST_THROTTLE!`**：
   - **第 1 步**：全局最大级别检查（`~1 ns`）；
   - **第 2 步（Precheck，只读零写）**：
     - 若状态为 `UNSEEN` / `SKIPPED_FIRST`，返回 `Some(0/1)` 且**不调用 `Instant::now()`**，从而在特定 `target` 关闭时保持零时钟开销；
     - 若状态 `>= 2` 且 `now - prev < interval_ns`，直接返回 `None` 短路，**完全跳过 `log4rs` 的 `ArcSwap` + `HashMap` 查找与 `$target` 求值**；
   - **第 3 步（Commit，`#[cold] #[inline(never)]`）**：仅当 `log_enabled!` 通过后执行原子 CAS 抢占并输出日志。

4. **`target:` 临时借用与单次求值保障**：
   - 所有带 `target: $target:expr` 的宏分支均采用 `match $target { __xlog_target => { let __xlog_target: &str = __xlog_target; ... } }`：
     - 兼容字面量 `"app.net"`、`&String` 自动解引用、以及临时所有权借用 `format!("sensor.{id}").as_str()`（避免 Rust 临时值在 `let` 分号处提前 drop 引发 `E0716`）；
     - 仅在真正需要检查 `log_enabled!` 或发射日志时求值，且严格只求值 **1 次**。

5. **泛型函数说明**：
   - 在 Rust 中，函数体内的 `static` 变量在所有泛型单态化实例间共享；因此泛型函数中的 `*_ONCE!` / `*_THROTTLE!` 按源码调用点共享限频状态（与 ROS2 调用点语义一致）。

---

## 5. `log4rs` 生命周期托管设计（`src/Init/mod.rs`）

### 5.1 全局状态与并发串行化

```rust
static INIT_LOCK: Mutex<()> = Mutex::new(());
static GLOBAL_HANDLE: OnceLock<Handle> = OnceLock::new();
static RELOAD_EPOCH: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
```

- **初始化顺序修复**：先调用 `log::set_boxed_logger(Box::new(logger))?`，仅在全局注册成功后再调用 `log::set_max_level(max_level)` 并保存 `Handle` 到 `GLOBAL_HANDLE`。彻底根治 `log4rs::init_raw_config` / `init_config` 重复调用失败却覆盖当前 `max_level` 的底层缺陷。
- **严格契约分离**：
  - `init_config` / `init_raw_config` / `init_from_yaml_str` / `init_file` / `init_file_with_deserializers`：仅允许首次成功，重复调用返回 `Err` 且保持现有配置不受任何影响；
  - `reload_config` / `reload_raw_config` / `reload_from_yaml_str` / `reload_file` / `reload_file_with_deserializers`：通过托管的 `Handle::set_config` 执行无锁 `ArcSwap` 原子热切换；
  - `flush()`：直接触发 `log::logger().flush()`，保障进程退出或崩溃钩子前日志不丢失。
- **严格校验、`FileFingerprint` 与 `Condvar` 即时世代隔离**：
  - 解析 YAML 配置时显式检查 `appenders_lossy` 返回的错误集合，任何未知 appender 或非法路径立即返回 `Err`，不再像原生 `log4rs::init_file` 那样静默打印 stderr 后返回 `Ok(())`；
  - 变更检测同时记录 `(mtime, len)` 及 Unix `(dev, ino)`，覆盖原子重命名与粗粒度时钟 tick 内的同秒覆写；
  - 当配置文件包含 `refresh_rate` 时，后台 `xlog-refresh` 线程在 `RELOAD_EPOCH` 的 `Condvar::wait_timeout` 上阻塞；一旦用户手动调用任意 `reload_*`，`epoch` 递增并 `notify_all()`，旧文件监听线程在微秒内立即被唤醒并退出，杜绝长周期 `refresh_rate` 导致的线程泄漏与配置回滚。
