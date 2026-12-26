# Python 绑定与 `abi3` 离线 Wheel 设计文档

> 对应工程：`bindings/python`（Crate `xlog-py`，PyPI/Wheel 分发名 `Xlog`，导入模块 `import Xlog`，基于 PyO3 `0.30` + `maturin`）

---

## 1. 技术选型与 `abi3-py39` 离线分发优势

采用 **PyO3 原生 CPython 扩展 + `maturin` 混合包布局 + `abi3-py39` 稳定 ABI**：

1. **一次构建，跨 6+ 个 Python 小版本离线通用**：
   - 启用 `pyo3 = { features = ["extension-module", "abi3-py39"] }` 后，产出的离线包为 `xlog-0.1.0-cp39-abi3-manylinux_...whl`（Linux 实测仅 **~700 KB**）；
   - 同一份 `.whl` 文件可直接离线安装至同架构下的 **CPython 3.9、3.10、3.11、3.12、3.13、3.14+**，彻底消除“每个 Python 小版本单独编一个 Wheel”的维护爆炸；
   - 构建主机无需安装 `libpython3-dev` 头文件与 `libpython.so`。
2. **GIL 友好设计**：
   - `init_file`、`init_from_yaml_str`、`reload_file`、`reload_from_yaml_str`、`flush` 及 `log_raw` 在进入 Rust `log4rs` 磁盘/控制台 I/O 前统一通过 `py.detach(...)` 释放 GIL，防止多线程业务被文件锁或日志轮转阻塞。
3. **混合 Python + Rust 包架构**：
   - `Xlog._native`（Rust `cdylib`）：负责全局 `log4rs` 交互、64 分片无锁调用点注册表与 4 个原生门控类；
   - `Xlog/__init__.py`（纯 Python 薄包装）：负责 `sys._getframe` 调用点捕获、惰性 `%`/callable 格式化、`stacklevel`、25 个 ROS2 函数及大小写别名、标准库 `XlogHandler` 桥接；
   - `Xlog/__init__.pyi` + `py.typed`：符合 PEP 484 / PEP 561，为 VS Code / PyCharm / mypy / pyright 提供完整静态类型补全。

---

## 2. Python 限频调用点识别与三档性能模型

Python 不具备编译期宏，无法在源码位置分配局部 `static AtomicU64`。为此本库设计了**三档递进式调用点管理模型**，兼顾“零心智 ROS2 体验”与“极速热循环性能”：

| 档位 | 写法示例 | 调用点识别机制 | 特点与适用场景 |
| :--- | :--- | :--- | :--- |
| **1. 默认自动模式** | `Xlog.info_throttle(1000, "x=%d", x)` | `sys._getframe(1 + stacklevel)` 提取纯整数 `(id(code), co_firstlineno, f_lasti)` 计算 128-bit 指纹，仅放行时才读取 `co_filename` / `f_lineno` | **零侵入、零字符串哈希、零 CPython 3.11+ `co_linetable` 解码开销**，可精确区分**同一行**的两个 `INFO_ONCE(...)` 甚至同行双 `lambda` |
| **2. 显式 `key` 模式** | `Xlog.info_throttle(1000, "x=%d", x, key="rx")` | 跳过 `sys._getframe`，直接以 128-bit 指纹哈希 `key` | 省去栈帧查询开销，支持跨多个辅助函数共享同一个限流桶 |
| **3. 原生门控句柄模式** | `gate = Xlog.Throttle(1000)` + `if gate.should_log(): ...` | Rust `#[pyclass(frozen)]` 内联 `AtomicU64` | **零栈帧查询、零分片哈希查表、零内存分配**，适合百万次/秒极热循环 |

### 64 分片防泄漏调用点注册表（`bindings/python/src/lib.rs`）

- 采用 64 个独立的 `RwLock<HashMap<(u64, u64), AtomicU64, BuildHasherDefault<PairIdentityHasher>>>` 分片：
  - 使用 8 字节分块纯 `u64` 双混合器生成独立 128-bit 指纹 `(k1, k2)`，在 32 位 `armv7` 平台彻底消除软件 `__multi3` 128 位乘法开销；
  - 分片路由使用 `k1 & 63`，哈希桶通过 `PairIdentityHasher` 直接使用独立的 `k2`，彻底消除 `std::collections::HashMap` 的 `SipHash-1-3` 二次哈希开销；
- `AtomicU64` **直接内联存储在 `HashMap` 槽位中**（无 `Arc` 堆分配，无 `Arc::clone`/`drop` 引用计数原子写），读路径（99.999% 命中）在共享读锁内直接运行 `Xlog::Runtime` 无锁原语，彻底避免多核缓存行乒乓；
- 单分片设置上限 `MAX_ENTRIES_PER_SHARD = 16_384`（总计 1,048,576 个调用点），若业务代码误传无界动态字符串（如 `key=str(uuid4())`）触发阈值则自动清空该分片，防止长稳服务发生内存泄漏。

---

## 3. 完整 API 速览

### 3.1 生命周期与级别常量

- 级别常量：`LEVEL_OFF (0)`、`LEVEL_ERROR (1)`、`LEVEL_WARN (2)`、`LEVEL_INFO (3)`、`LEVEL_DEBUG (4)`、`LEVEL_TRACE (5)`
- 生命周期：`init_file(path)`、`init_from_yaml_str(yaml_str)`、`reload_file(path)`、`reload_from_yaml_str(yaml_str)`、`flush()`、`is_initialized()`、`is_enabled(level, target=None)`、`version()`、`reset_callsites()`

### 3.2 25 个 ROS2 日志函数（含 `warning_*` 与全大写别名）

- 小写主 API（PEP 8）：
  - `trace` / `debug` / `info` / `warn` / `warning` / `error`
  - `*_once(msg, *args, target=None, key=None, stacklevel=1)`
  - `*_skipfirst(msg, *args, target=None, key=None, stacklevel=1)`
  - `*_throttle(period_ms, msg, *args, target=None, key=None, stacklevel=1)`
  - `*_skipfirst_throttle(period_ms, msg, *args, target=None, key=None, stacklevel=1)`
- 全大写别名（与 Rust/C++ 心智一致）：`TRACE`..`ERROR`、`*_ONCE`、`*_SKIPFIRST`、`*_THROTTLE`、`*_SKIPFIRST_THROTTLE`。

### 3.3 惰性格式化（避免被限流时白白拼接字符串）

1. **`%` 惰性占位符**：`Xlog.info_throttle(1000, "pkt=%d err=%s", pkt_id, err)` —— 窗口内被抑制时不执行 `%` 拼接；
2. **Callable 惰性求值**：`Xlog.debug_throttle(5000, lambda: heavy_dump(state))` —— 仅在级别开启且限流放行时调用闭包。

### 3.4 原生门控类

- `Xlog.Once()`
- `Xlog.SkipFirst()`
- `Xlog.Throttle(period_ms: int)`
- `Xlog.SkipFirstThrottle(period_ms: int)`

均提供线程安全方法 `.should_log(level=LEVEL_INFO, target=None)` 与 `.reset()`。

### 3.5 Python 标准库 `logging` 桥接

```python
import logging
import Xlog

Xlog.init_file("conf/LogConf.yaml")
Xlog.install_stdlib_bridge(level=logging.INFO, replace_handlers=True)

# 任意第三方库的标准 logging 输出自动进入同一个 log4rs 文件与轮转策略
logging.getLogger("urllib3").warning("connection pool nearly full")
Xlog.flush()
```

---

## 4. 验证覆盖项（`bindings/python/tests/test_xlog.py`）

离线安装实际生成的 `.whl` 后，自动化测试覆盖 7 大场景：
1. 重复 `init_from_yaml_str` 抛出 `RuntimeError` 且绝不污染生效的 `max_level`；
2. 5 级基础日志、`warning` 与大写别名、精确捕获 Python 文件名与行号；
3. ROS2 四种频率形态、同行双调用独立性（`f_lasti`）及 callable 惰性求值验证；
4. 显式 `key=` 路由与 4 个原生门控类（含 `.reset()` 与时间窗推进）；
5. 8 线程 `Barrier` 并发严格计数（`ONCE=1`、`SKIPFIRST=7`、`THROTTLE=1`、`SKIPFIRST_THROTTLE=1`）；
6. `XlogHandler` / `install_stdlib_bridge` 桥接与 `reload_file` 运行时热重载；
7. 单字典 `%` 格式化（`%(name)s`）、非法 `%` 格式串容错回退、关闭级别下负数 `period_ms` 确定性抛 `ValueError` 及 `stacklevel=2` 封装调用点隔离。
