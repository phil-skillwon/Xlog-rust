# Xlog-rust 多语言统一架构设计（Rust + C/C++ + Python）

> 适用版本：`Xlog-rust v0.1.2`

---

## 1. 架构目标

本仓库采用 **“单一 Rust 核心 + 零耦合多语言绑定层”** 的单仓 Cargo Workspace 架构，使同一个开源项目同时向三类工程交付原生体验：

| 目标语言 | 分发形态 | 对外标识 | 底层实现 | 核心约束 |
| :--- | :--- | :--- | :--- | :--- |
| **Rust** | Crate（源码 / crates.io / Git） | 包名 `Xlog-rust`，库名 `Xlog` | 根包 `src/` | 零 FFI / PyO3 依赖，向下游隐藏 `log` 依赖 |
| **C / C++** | 动态库 + 静态库 + 头文件 + CMake | `libXlog.so` / `libXlog.a`（Win: `Xlog.dll`/`.lib`），`Xlog.h` + `Xlog.hpp` | `bindings/c`（`cdylib` + `staticlib`） | 稳定 C-ABI，永不跨 FFI unwind，支持全部 25 个 ROS2 宏与防冲突开关 |
| **Python** | 离线平台 Wheel（`abi3-py39`） | 包名 `Xlog`，模块 `import Xlog` | `bindings/python`（PyO3 + `maturin`） | 单 Wheel 跨 Python 3.9–3.14+ 通用，自动调用点识别 + 显式 `key`/句柄 + 释放 GIL |

---

## 2. 仓库目录与 Cargo Workspace 拓扑

根目录保留为纯 Rust 核心 Crate，同时声明 `[workspace]` 且将 `default-members = ["."]` 指向根包：

```text
Xlog-rust/
├── Cargo.toml                  # 根 [package] (Xlog-rust) + [workspace] (default-members = ["."])
├── src/                        # 纯 Rust 核心实现 (Init / Macros / Runtime)
├── benches/HotPathBench.rs     # 零依赖热路径微基准测试
├── examples/BasicUsage.rs      # Rust 示例
├── tests/                      # Rust 单元测试与多进程隔离生命周期集成测试
├── bindings/
│   ├── c/                      # Workspace 成员: xlog-c (crate-type = ["cdylib", "staticlib"])
│   │   ├── Cargo.toml
│   │   ├── src/lib.rs          # C-ABI 导出层 (catch_unwind + thread_local last_error)
│   │   ├── include/
│   │   │   ├── Xlog.h          # 独立 C99+/C++11+ 头文件 (25 宏 + target 变体 + 栈缓冲 printf)
│   │   │   └── Xlog.hpp        # 可选现代 C++ 封装 (FlushGuard / string_view / C++20 std::format)
│   │   ├── cmake/XlogConfig.cmake
│   │   ├── CMakeLists.txt
│   │   └── tests/              # C99/C11 与 C++17/C++20 动/静态库全量测试
│   └── python/                 # Workspace 成员: xlog-py (PyO3 abi3-py39 cdylib)
│       ├── Cargo.toml
│       ├── pyproject.toml      # maturin 构建配置 (name = "Xlog", module = "Xlog._native")
│       ├── src/lib.rs          # 64 分片状态表 + 释放 GIL + 4 个原生门控 #[pyclass]
│       ├── python/Xlog/
│       │   ├── __init__.py     # 25 个 ROS2 函数 + 大写别名 + 惰性格式化 + XlogHandler
│       │   ├── __init__.pyi    # PEP 484 完整类型存根
│       │   └── py.typed        # PEP 561 标记
│       └── tests/test_xlog.py  # 离线 Wheel 端到端测试
├── scripts/
│   └── build_dist.sh           # 一键构建、离线归集 dist/ 与四端联合验证脚本
└── doc/                        # 随仓库提交的完整架构、审计、性能、绑定与打包文档
```

```mermaid
flowchart LR
    Core["Xlog-rust (根包 / 纯 Rust 核心)<br/>Runtime 无锁原语 + Init Handle 托管 + log4rs"]
    RustApp["Rust 下游工程<br/>use Xlog::*"]
    CAbi["bindings/c (xlog-c)<br/>cdylib + staticlib"]
    PyExt["bindings/python (xlog-py)<br/>PyO3 abi3-py39 + maturin"]
    CApp["C / C++ 工程<br/>#include Xlog.h / Xlog.hpp<br/>libXlog.so / libXlog.a"]
    PyApp["Python 3.9–3.14+ 工程<br/>pip install Xlog*.whl<br/>import Xlog"]

    Core --> RustApp
    Core --> CAbi --> CApp
    Core --> PyExt --> PyApp
```

### 为什么选“根包保留 + `bindings/` 子成员”而非迁移核心到 `crates/`？
1. **对已有 Rust 用户 100% 零破坏**：通过 Git URL 或本地路径依赖根仓库的工程无需修改任何路径；
2. **依赖完全隔离**：`default-members = ["."]` 使得纯 Rust 开发者执行 `cargo test`/`cargo build` 时完全不编译 `pyo3` 或生成 `cdylib/staticlib`；
3. **单锁文件协同演进**：三端共享同一个 `Cargo.lock` 与同一套 `Xlog::Runtime` / `Xlog::Init` 源码，任何核心 BUG 修复与限频优化一次修改即三端同步生效。

---

## 3. 三端统一语义与能力对齐矩阵

| 能力维度 | Rust (`Xlog`) | C / C++ (`Xlog.h` / `Xlog.hpp`) | Python (`import Xlog`) |
| :--- | :--- | :--- | :--- |
| **首次初始化** | `init_file` / `init_from_yaml_str` / `init_raw_config` / `init_config` | `xlog_init` / `xlog_init_file` / `xlog_init_str` | `init_file` / `init_from_yaml_str` |
| **运行时热重载** | `reload_file` / `reload_from_yaml_str` / `reload_raw_config` / `reload_config` | `xlog_reload_file` / `xlog_reload_str` | `reload_file` / `reload_from_yaml_str` |
| **重复初始化契约** | 返回 `Err`，绝不污染当前 `max_level` | 返回 `false` + 写入 `xlog_last_error()`，绝不污染 `max_level` | 抛出 `RuntimeError`，绝不污染 `max_level` |
| **强制刷盘** | `Xlog::flush()` | `xlog_flush()` / `Xlog::FlushGuard` | `Xlog.flush()` |
| **25 个 ROS2 形态** | 全大写宏（`INFO_THROTTLE!` 等） | `XLOG_*` 安全前缀 + 默认短宏（`XLOG_NO_SHORT_MACROS` 可关） | 小写主 API（`info_throttle`）+ `warning_*` + 大写别名（`INFO_THROTTLE`） |
| **调用点状态存储** | 编译期局部 `static AtomicBool/AtomicU64`（1–8 B） | 调用点 `XLOG_ALIGN8 static uint64_t`（8 B，由 Rust `AtomicU64` 原子访问） | 默认 `(id(code), co_firstlineno, f_lasti)` 纯整数 128-bit 指纹分片表（延迟提取文件名与行号）；支持 `key=` 与可复用原生对象 `Once`/`Throttle` |
| **惰性格式化短路** | 宏条件短路，未放行时零参数求值 | `xlog_*_should_log` 返回 `false` 时跳过 `vsnprintf` 与参数求值 | 级别/限流未放行时跳过 `%` 格式化与 `callable` 调用 |
| **源文件与行号** | Rust `file!()` / `line!()` / `module_path!()` | C/C++ `__FILE__` / `__LINE__` | Python `frame.f_code.co_filename` / `frame.f_lineno` / `__name__`（支持 `stacklevel`） |
| **错误处理模型** | `LogResult` (`Result<T, Box<dyn Error + Send + Sync>>`) | `bool` 返回值 + 线程局部 `xlog_last_error()` | 标准 `RuntimeError` / `ValueError` |

---

## 4. 跨语言边界安全契约

1. **进程级单例日志器**：
   - `log` 门面在一个 OS 进程内只允许注册 1 个全局 logger。若同一个进程同时加载了使用 `Xlog` 的 Rust/C++/Python 模块，应由主进程统一调用 1 次 `init_*`；若动态库分别静态链接各自副本则会拥有独立符号域，推荐共享同一动态库或统一宿主初始化。
2. **Panic 绝不跨 FFI 边界传播**：
   - `bindings/c` 所有非平凡入口使用 `std::panic::catch_unwind`，捕获 panic 后转写 `LAST_ERROR` 并返回 `false`；
   - `bindings/python` 由 PyO3 自动将 Rust panic 转换为 Python `PanicException`，不会导致解释器直接 abort。
3. **并发与 GIL 隔离**：
   - Rust 与 C/C++ 热路径全无锁；
   - Python 在执行文件初始化、热重载、刷盘与 `log4rs` 写入时通过 `py.detach(...)` 释放 GIL，确保多线程日志写入不阻塞其他 Python 线程执行。
4. **编码约定**：
   - 跨边界文本统一采用 UTF-8；C 侧若传入非合法 UTF-8 字节串，采用 `String::from_utf8_lossy` 安全替换而不崩溃。
