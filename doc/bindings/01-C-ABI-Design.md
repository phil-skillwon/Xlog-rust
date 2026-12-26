# C / C++ C-ABI 与头文件设计文档

> 对应工程：`bindings/c`（Crate `xlog-c`，库产物 `libXlog.so` / `libXlog.a` / `Xlog.dll` / `Xlog.lib`，头文件 `Xlog.h` + `Xlog.hpp`）

---

## 1. 设计原则与关键 ABI 陷阱规避

在将 Rust 日志库通过 C-ABI 暴露给 C99/C11/C17/C23 与 C++11/17/20/23 工程时，重点规避了以下常见 FFI 陷阱：

1. **修复 `enum _bool` 与 Rust `bool` 的 ABI 字节数不匹配隐患**：
   - 早期 C89 风格的 `typedef enum _bool { false = 0, true } bool;` 在 C ABI 中占 **4 字节（`int`）**，而 Rust `extern "C" fn() -> bool` 返回 **1 字节 `_Bool`**（x86_64 仅设置 `%al`，高 24 位未定义！），且在 C23 标准下 `bool`/`true`/`false` 已成为关键字会导致直接编译失败；
   - `Xlog.h` 统一使用标准 `<stdbool.h>` + `<stdint.h>`，与 Rust `bool` / `int32_t` / `uint32_t` / `uint64_t` / `size_t` 保持 100% 跨平台 ABI 精确对齐。

2. **为何不在 Rust 侧直接导出 `extern "C" fn xlog_info(fmt: *const c_char, ...)`？**
   - 稳定版 Rust 尚未稳定 `c_variadic`（`va_list`）定义；且 C 变参跨 FFI 无法保留调用点的 `__FILE__` / `__LINE__`，更无法享受编译期格式串检查；
   - 因此 `libXlog` 导出零变参、带显式长度的 `xlog_log_raw(level, target, file, line, msg, msg_len)`，而在 `Xlog.h` 中以 `static inline` 函数 `xlog_vprintf_log` / `xlog_printf_log` 完成 `vsnprintf`：
     - **零堆分配快路径**：内置 `char stack_buf[1024]`，99% 日志直接在栈上格式化，仅超长消息（≥ 1024 字节）自动 `malloc` 回退；
     - **编译期格式静态检查**：对 GCC/Clang 标注 `__attribute__((format(printf, ...)))`，编译期拦截 `%d`/`%s` 类型错配；
     - **保留精确源码位置**：宏自动注入 `__FILE__` 与 `__LINE__`；
     - **完全兼容精简风格**：依然提供 `xlog_init`、`xlog_init_str`、`xlog_error`、`xlog_warn`、`xlog_info`、`xlog_debug`、`xlog_trace` 直接函数入口。

3. **严格 ISO C99+/C++11+ 零 GNU 扩展变参宏**：
   - 传统 `#define INFO(format, args...) xlog_info(format, ##args)` 依赖 GNU 扩展，在 `-Wpedantic -Werror` 或部分 MSVC 模式下会告警；
   - `Xlog.h` 采用 `XLOG_INFO(...) -> xlog_printf_log(..., __VA_ARGS__)`，无论是单参数 `INFO("ready")` 还是多参数 `INFO("x=%d", x)`，在 **C99、C11、C++17、C++20 的 `-Wall -Wextra -Wpedantic -Werror`** 下均零告警通过。

4. **C/C++ 通用 8 字节对齐单原子调用点状态**：
   - C11 `<stdatomic.h>` 与 C++11 `<atomic>` 头文件不兼容；
   - `Xlog.h` 在宏内声明 `XLOG_ALIGN8 static uint64_t xlog_state_ = 0;`（注意 `alignas(8)` / `_Alignas(8)` 置于 `static` 之前，严格符合 C11 与 C++11+ 声明说明符语法）；
   - C/C++ 代码从不直接读写 `xlog_state_`，全部读写经由 Rust 侧 `AtomicU64::from_ptr(state)` 原子操作完成（并校验非空与 8 字节对齐），无数据竞争且与 Rust 核心共享同一套无锁限频算法。

5. **永不跨 FFI Panic Unwind + 析构期安全 TLS 错误查询**：
   - 所有导出函数均由 `std::panic::catch_unwind` 包裹；
   - 失败返回 `false` 并将错误描述写入 `thread_local! LAST_ERROR`，通过 `const char* xlog_last_error(void)` 获取（使用 `LAST_ERROR.try_with(...)` 确保即便在 C++ 静态对象析构/线程销毁期也绝不 panic；返回指针在下一次同线程 `xlog_init*`/`xlog_reload*` 或线程退出前有效，永不为 `NULL`）。

---

## 2. C-ABI 导出符号清单

| 分类 | C 函数签名 | 说明 |
| :--- | :--- | :--- |
| **元信息与错误** | `const char* xlog_version(void)` | 返回库版本号字符串（静态生命周期） |
| | `const char* xlog_last_error(void)` | 返回当前线程最近一次失败原因（无错误为 `""`） |
| **生命周期** | `bool xlog_init(const char* conf_file)` | `xlog_init_file` 别名，兼容精简习惯 |
| | `bool xlog_init_file(const char* conf_file)` | 首次从配置文件初始化（支持 YAML 严格校验与 `refresh_rate`） |
| | `bool xlog_init_str(const char* conf_str)` | 首次从 YAML 字符串初始化 |
| | `bool xlog_reload_file(const char* conf_file)` | 运行时原子热重载配置文件 |
| | `bool xlog_reload_str(const char* conf_str)` | 运行时原子热重载 YAML 字符串 |
| | `void xlog_flush(void)` | 刷新全部 appender 缓冲区 |
| | `bool xlog_is_initialized(void)` | 查询全局日志器是否已初始化 |
| **级别与限频原语** | `bool xlog_max_level_allows(int32_t level)` | 全局最大级别 1 次原子读快速预检 |
| | `bool xlog_is_enabled(int32_t level, const char* target)` | 校验 `(level, target)` 是否开启（`target == NULL` 默认 `"Xlog"`） |
| | `bool xlog_once_precheck(uint64_t* state, int32_t level)` | `ONCE` 只读预检（需传入可写 8 字节对齐状态指针以兼容 ARMv7 `ldrexd`/`strexd`） |
| | `bool xlog_once_should_log(uint64_t* state, int32_t level, const char* target)` | 无锁 `ONCE` 判定（已触发后纯只读返回 `false`） |
| | `bool xlog_skipfirst_should_log(uint64_t* state, int32_t level, const char* target)` | 无锁 `SKIPFIRST` 判定 |
| | `uint64_t xlog_throttle_precheck(uint64_t* state, int32_t level, uint64_t period_ms)` | `THROTTLE` 只读预检（返回 `XLOG_PRECHECK_SUPPRESSED` 表示窗口内短路，跳过 `target` 求值） |
| | `bool xlog_throttle_commit(uint64_t* state, int32_t level, const char* target, uint64_t hint, uint64_t period_ms)` | `THROTTLE` 两阶段提交 |
| | `bool xlog_throttle_should_log(uint64_t* state, int32_t level, const char* target, uint64_t period_ms)` | 无锁单调时钟 `THROTTLE` 一步判定 |
| | `uint64_t xlog_skipfirst_throttle_precheck(uint64_t* state, int32_t level, uint64_t period_ms)` | `SKIPFIRST_THROTTLE` 只读预检（返回 `XLOG_PRECHECK_SUPPRESSED` 短路） |
| | `bool xlog_skipfirst_throttle_commit(uint64_t* state, int32_t level, const char* target, uint64_t hint, uint64_t period_ms)` | `SKIPFIRST_THROTTLE` 两阶段提交 |
| | `bool xlog_skipfirst_throttle_should_log(uint64_t* state, int32_t level, const char* target, uint64_t period_ms)` | 单原子 `SKIPFIRST_THROTTLE` 一步判定 |
| **日志发射** | `void xlog_log_raw(int32_t level, const char* target, const char* file, uint32_t line, const char* msg, size_t msg_len)` | 直接委托 `log4rs::Logger::log` 写入 UTF-8 切片（无冗余 `logger.enabled` 二次查表） |

---

## 3. 宏体系与防命名冲突策略

### 3.1 始终可用的安全前缀宏（共 50 个：25 默认 target + 25 显式 target）

对 `TRACE` / `DEBUG` / `INFO` / `WARN` / `ERROR` 五大级别分别提供：
- `XLOG_<LVL>(...)` / `XLOG_<LVL>_TARGET(target, ...)`
- `XLOG_<LVL>_ONCE(...)` / `XLOG_<LVL>_ONCE_TARGET(target, ...)`
- `XLOG_<LVL>_SKIPFIRST(...)` / `XLOG_<LVL>_SKIPFIRST_TARGET(target, ...)`
- `XLOG_<LVL>_THROTTLE(period_ms, ...)` / `XLOG_<LVL>_THROTTLE_TARGET(target, period_ms, ...)`
- `XLOG_<LVL>_SKIPFIRST_THROTTLE(period_ms, ...)` / `XLOG_<LVL>_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...)`

### 3.2 短宏开关（防 `<windows.h>` / glog / OpenCV 冲突）

- **默认开启**：直接 `#include "Xlog.h"` 即可使用 `INFO(...)`、`ERROR(...)`、`INFO_THROTTLE(1000, ...)`、`WARN_SKIPFIRST(...)` 等短宏；
- **按需关闭**：若项目中引入了定义 `#define ERROR 0` 的 `<windows.h>` 或 glog/OpenCV，只需在包含前加一行：
  ```c
  #define XLOG_NO_SHORT_MACROS
  #include "Xlog.h"
  ```
  即可完全屏蔽短宏，仅使用无冲突的 `XLOG_*` 前缀宏（已在 `bindings/c/tests/test_cpp_api.cpp` 中通过 `#define ERROR 0xDEADBEEF` 实测验证）。

---

## 4. 可选现代 C++ 头文件 `Xlog.hpp`

`bindings/c/include/Xlog.hpp` 基于 `Xlog.h` 做百行级零开销薄封装，不引入额外编译期依赖：

- `enum class Xlog::Level : int32_t` 强类型日志级别；
- `Xlog::init_file` / `init_from_yaml_str` / `reload_file` / `reload_from_yaml_str`（支持 `std::string` 与 `std::string_view`）；
- `Xlog::FlushGuard`：不可拷贝/不可移动的 RAII 守卫，作用域退出（含异常栈展开）自动调用 `xlog_flush()`；
- `Xlog::log_raw(Level, std::string_view, ...)`：直接传递 `data() + size()`，无需 NUL 结尾与 `strlen`；
- **C++20 `std::format` 支持**：自动检测 `(__cplusplus >= 202002L || _MSVC_LANG >= 202002L)` 与 `__cpp_lib_format >= 202207L`（P2508R1 标准 `std::format_string`），提供 `XLOG_FMT_INFO("val={}", v)` 等类型安全且支持短路求值的格式化宏。

---

## 5. 链接与 CMake 集成

### 5.1 动态库 vs 静态库

| 链接方式 | 预处理器宏 | 链接参数（Linux） | 适用场景 |
| :--- | :--- | :--- | :--- |
| **动态库 `libXlog.so`** | 无 | `-L dist/c/lib -lXlog -Wl,-rpath,$ORIGIN` | 多可执行文件/插件共享日志器单例、减小可执行文件体积 |
| **静态库 `libXlog.a`** | `-DXLOG_STATIC`（Windows 必须，Linux 可选） | `dist/c/lib/libXlog.a -lpthread -ldl -lm` | 嵌入式单二进制零外部依赖部署 |

### 5.2 CMake 下游接入示例

`dist/c/cmake/XlogConfig.cmake` 已提供 `Xlog::shared` 与 `Xlog::static` 两个标准 Imported Target：

```cmake
list(APPEND CMAKE_PREFIX_PATH "/path/to/dist/c/cmake")
find_package(Xlog REQUIRED)

add_executable(my_robot main.cpp)
# 二选一：链接动态库或静态库
target_link_libraries(my_robot PRIVATE Xlog::shared)
# target_link_libraries(my_robot PRIVATE Xlog::static)
```
