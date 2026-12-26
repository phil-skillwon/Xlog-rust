# 热路径性能分析与优化实测报告

> 测试环境：Linux `x86_64`，`rustc 1.100.1`，`log4rs 1.4.0`，`--release` 优化模式，基准源码见 [benches/HotPathBench.rs](../../benches/HotPathBench.rs)

---

## 1. 瓶颈定位：为什么原实现的热路径慢 1–2 个数量级？

通过对 `log 0.4.35` 与 `log4rs 1.4.0` 源码的逐行剖析，我们发现原宏展开存在 **4 个核心性能瓶颈**：

1. **瓶颈 A（最严重）：`*_ONCE!` 已触发后仍每次调用 `log_enabled!`**
   - 原实现先调 `log_enabled!` 再查 `AtomicBool`；
   - 在 `log4rs 1.4.0` 中，`Logger::enabled` 每次都要执行：
     1. 动态分发 `&'static dyn Log` 虚函数调用；
     2. `ArcSwap::load()`（获取并释放无锁读保护槽 / 原子屏障）；
     3. `ConfiguredLogger::find(target)`（按 `"::"` 切分字符串并逐段查 `FnvHashMap`）！
   - 对于已触发的 `INFO_ONCE!`，明明 1 条 `Relaxed` 读（`< 1 ns`）就能永久短路，原实现却在每次循环白白付出 `73~139 ns`！

2. **瓶颈 B：`*_THROTTLE!` / `*_SKIPFIRST_THROTTLE!` 窗口期内每次都要做 `ArcSwap + HashMap` 查找**
   - 在 100kHz+ 实时控制/信号处理循环中，99.99% 的调用都落在限流窗口内被抑制；
   - 原实现先查 `log_enabled!`（`~75 ns`）再查 `Instant::now()`（`~30 ns`），单次被拦截开销高达 `110~115 ns`。

3. **瓶颈 C：`*_SKIPFIRST!` 首次跳过后的每一次日志都做双倍 `log4rs` 查找**
   - 原实现每次命中都先执行 `log_enabled!`（1 次 `ArcSwap` + `find`），再执行 `log::log!`（第 2 次 `ArcSwap` + `find`），导致单次发射成本直接翻倍（`286.85 ns`）。

4. **瓶颈 D：`*_THROTTLE!(0, ...)` 零间隔仍调时钟 + 过度 `#[inline]` 污染 I-cache + `u128` 算术**
   - 原实现即使 `period_ms == 0` 也执行 `log_enabled!` + `Instant::now()` + CAS 写；
   - 原实现将 `OnceLock::get_or_init`、CAS 自旋循环等冷路径全部标记 `#[inline]` 内联进每个业务调用点，增大二进制体积并挤占 L1 指令缓存；
   - `Duration::as_nanos()` 使用 `u128` 乘法，在 32 位 / 嵌入式 ARM 目标上会引入软乘库调用。

---

## 2. 实施的 5 项核心优化

| 优化项 | 具体做法 | 收益 |
| :--- | :--- | :--- |
| **OPT-1：`ONCE` 原子优先短路** | 先读 `__XLOG_ONCE_LOGGED.load(Relaxed)`，已为 `true` 时直接退出，彻底跳过 `log_enabled!`、`$target` 与参数求值 | 消除 100% 后续 `ArcSwap` + `HashMap` 查找，**提速 100×–190×** |
| **OPT-2：`THROTTLE` / `SKIPFIRST_THROTTLE` 两阶段预检** | 先做 1 ns 全局 `max_level()` 检查 -> `precheck` 只读判定时间窗，窗口期内直接返回 `None` 跳过 `log_enabled!`；未初始化态（`0`/`1`）不调 `Instant::now()`，保住禁用目标零时钟特性 | 窗口期内彻底消除 `log4rs` 查表，**提速 3.47×–3.60×** |
| **OPT-3：`SKIPFIRST` 首次后直达 `log::log!`** | `__XLOG_SKIPFIRST_DONE` 置位后跳过前置 `log_enabled!`，与标准 `INFO!` 保持完全一致的单次查找路径 | 消除 50% `ArcSwap` + `HashMap` 查找，**提速 2.01×** |
| **OPT-4：合并单 `AtomicU64` + `period_ms == 0` 快路径** | `SKIPFIRST_THROTTLE` 静态状态从 16 B 减半至 8 B；`period_ms == 0` 直通 `log::log!` 免除时钟查询与 CAS | 内存减半 + 零间隔**提速 2.54×** |
| **OPT-5：冷路径 `#[cold] #[inline(never)]` 外提 + 纯 `u64` 纳秒算术** | 将 `OnceLock` 初始化、首次 `swap`、CAS 提交外提为冷函数；`steady_now_ns()` 改用 `secs.saturating_mul(1e9) + subsec_nanos` 纯 `u64` 计算 | 缩小宏展开机器码体积，保护热循环 L1 I-cache，提升 32 位/嵌入式效率 |

---

## 3. 修复前后实测基准对比（`--release`，每项 5,000,000 次迭代）

测试配置：真实 `log4rs::Logger`（空 appender 列表，消除磁盘/终端系统调用抖动，100% 真实运行 `ArcSwap::load()`、`ConfiguredLogger::find()` 与级别过滤），配置包含 `root = Info` 及 2 个子模块 logger（`hot::disabled = Warn`、`hot::deep::sub::module = Info`）。

| 基准场景 | 优化前 (ns/op) | 优化后 (ns/op) | 加速比 | 核心变化原因 |
| :--- | :---: | :---: | :---: | :--- |
| **S1**: `DEBUG_ONCE!`（全局级别关闭） | 1.05 | 1.32 | ~1.0× | 同样 1 次 `Relaxed` 读即短路（波动在 ±0.3 ns 测量噪声内） |
| **S2**: `DEBUG_THROTTLE!`（全局级别关闭） | 2.76 | 2.96 | ~1.0× | 同为全局 `max_level` 极速短路 |
| **S3**: `INFO_ONCE!`（已触发，默认 target） | **73.35** | **0.73** | **100.5×** | 彻底消除 `log4rs` `ArcSwap` + `HashMap` 查找 |
| **S4**: `INFO_ONCE!`（已触发，4 段显式 target） | **138.61** | **0.73** | **189.9×** | 彻底消除 4 段 `"::"` 切分与 4 次 `FnvHashMap` 查找 |
| **S5**: `INFO_THROTTLE!(60s)`（窗口内抑制） | **110.33** | **31.83** | **3.47×** | 两阶段预检跳过 `log_enabled!`，仅剩单次 vDSO `Instant::now()` |
| **S6**: `INFO_SKIPFIRST_THROTTLE!(60s)`（窗口内抑制） | **114.95** | **31.93** | **3.60×** | 单 `AtomicU64` + 两阶段预检跳过 `log_enabled!` |
| **S7**: `INFO_SKIPFIRST!`（首次后发射，4 段 target） | **286.85** | **142.75** | **2.01×** | 消除重复 `log_enabled!`，`ArcSwap` + `HashMap` 减半 |
| **S8**: `INFO_THROTTLE!(0ms)`（零间隔发射） | **192.19** | **75.57** | **2.54×** | 跳过 `Instant::now()`、CAS 与冗余 `log_enabled!` |
| **S9**: `INFO_ONCE!`（局部 target 关闭，`max_level=Info`） | 108.84 | 97.03 | **1.12×** | 冷路径外提改善分支预测与代码布局 |

---

## 4. 工程权衡说明

1. **为什么不为每个调用点 `AtomicU64` 加 `#[repr(align(64))]` 防伪共享？**
   - `*_ONCE!` 与 `*_SKIPFIRST!` 在首次触发后终身只读，处于 MESI 协议 `Shared` 状态，多核并发读**零伪共享**；
   - `*_THROTTLE!` 仅在每个 `period_ms` 窗口边界发生 1 次写操作，写入频率极低；
   - 若强制 64 字节对齐，静态 `.bss` 占用会膨胀 **8 倍**（8 B → 64 B），不利于嵌入式与大型二进制工程。因此保持自然 8 字节对齐是更优平衡点。
2. **为什么仍采用 `std::time::Instant`（~30 ns）而非后台粗粒度时钟线程？**
   - `Instant::now()` 零后台线程、零全局唤醒功耗、纳秒级单调精度，在 31.8 ns/op 下单核吞吐已超 **3,100 万次/秒**，满足绝大多数实时系统要求；若未来出现超 100MHz 极硬实时场景，可作为可选 feature 扩展粗粒度时钟源（如 `CLOCK_MONOTONIC_COARSE`）。

---

## 5. 复现基准命令

```bash
cargo bench --bench HotPathBench
```
