# 四端构建、验证与离线打包分发指南

> 适用版本：`Xlog-rust v0.1.2`

---

## 1. 环境前置要求

| 目标 | 必需工具 | 说明 |
| :--- | :--- | :--- |
| **Rust 核心** | `rustc >= 1.88`、`cargo` | Edition 2024 |
| **C / C++ 绑定** | `cargo` + 系统 C/C++ 编译器（Linux `gcc`/`g++`、macOS `clang`、Windows MSVC） | 生成 `libXlog.so`/`.a` 与 `Xlog.h`/`.hpp` |
| **Python 离线 Wheel** | Python ≥ 3.9 + 隔离 `.venv` 内安装 `maturin` | 无需安装 `libpython-dev`；`abi3-py39` 单包跨 3.9–3.14+ 通用 |

### 初始化隔离 Python `.venv`（绝不污染系统全局环境）

```bash
# 标准方式
python3 -m venv .venv
.venv/bin/pip install --upgrade pip maturin

# 若 Ubuntu/Debian 未安装 python3-venv 的 ensurepip，可使用系统 pip 引导隔离 venv：
python3 -m venv --without-pip .venv
python3 -m pip --python .venv/bin/python install pip maturin
```

---

## 2. 一键构建与四端全量验证脚本

仓库内置 [scripts/build_dist.sh](../../scripts/build_dist.sh)，支持一键打包并验证全部产物：

```bash
# 全量构建 C/C++ SDK + Python abi3 Wheel，并自动跑通 Rust / C99 / C11 / C++17 / C++20 / Python 全部测试
./scripts/build_dist.sh --verify

# 仅打包不跑验证
./scripts/build_dist.sh

# 仅构建 C/C++ 产物（无 Python 环境时）
./scripts/build_dist.sh --skip-python --verify

# 仅构建 Python 离线 Wheel
./scripts/build_dist.sh --skip-c --verify

# 交叉编译指定目标平台（需已安装对应 rustup target 与 C 交叉链接器）
./scripts/build_dist.sh --target aarch64-unknown-linux-gnu --skip-python
./scripts/build_dist.sh --target armv7-unknown-linux-gnueabihf --skip-python
./scripts/build_dist.sh --target x86_64-pc-windows-msvc --skip-python
```

### 生成的离线分发目录结构（`dist/`）

```text
dist/
├── Xlog-c-0.1.2-linux-x86_64.tar.gz          # C/C++ 一体化离线压缩包（约 3.1 MB，解压即用）
├── c/
│   ├── include/
│   │   ├── Xlog.h                             # C99+/C++11+ 独立头文件
│   │   └── Xlog.hpp                           # 可选现代 C++ 封装头文件
│   ├── lib/
│   │   ├── libXlog.so                         # 动态库（约 1.7 MB，thin LTO + strip debuginfo）
│   │   └── libXlog.a                          # 静态库（约 12 MB，thin LTO + strip debuginfo）
│   └── cmake/
│       └── XlogConfig.cmake                   # CMake find_package(Xlog) 配置文件（支持 Linux/Win MSVC/MinGW）
└── python/
    └── xlog-0.1.2-cp39-abi3-manylinux_2_34_x86_64.whl  # Python 3.9–3.14+ 离线 Wheel（约 700 KB）
```

---

## 3. 内网 / 离线目标机部署指南

### 3.1 Python 离线安装

将 `dist/python/xlog-*.whl` 拷贝至内网目标机，执行：

```bash
# 指定目录离线安装（零网络请求、零外部 Python 依赖）
pip install --no-index --find-links ./python Xlog

# 或直接指定 wheel 文件路径
pip install --no-deps ./xlog-0.1.2-cp39-abi3-manylinux_2_34_x86_64.whl

# 快速冒烟验证
python3 -c "import Xlog; print('Xlog version:', Xlog.__version__)"
```

> **Linux glibc 兼容性提示**：本机直接用 `maturin build` 编译的 Wheel 会标记当前宿主机 glibc 版本（如 `manylinux_2_34`）。若需部署到 CentOS 7 / Ubuntu 18.04/20.04 等较老 Linux 发行版，建议使用官方 `manylinux_2_28` 或 `manylinux2014` Docker 容器构建（见第 5 节）。

### 3.2 C / C++ 离线接入

将 `dist/Xlog-c-0.1.2-<os>-<arch>.tar.gz` 解压至目标工程的 `third_party/Xlog/`：

```bash
# 方式 1：GCC 动态链接
gcc -std=c11 main.c -I third_party/Xlog/c/include -L third_party/Xlog/c/lib -lXlog -Wl,-rpath,'$ORIGIN/third_party/Xlog/c/lib' -o app

# 方式 2：GCC 静态链接（单文件部署，目标机无需 libXlog.so）
gcc -std=c11 -DXLOG_STATIC main.c -I third_party/Xlog/c/include third_party/Xlog/c/lib/libXlog.a -lpthread -ldl -lm -o app_static

# 方式 3：G++ C++20 集成（启用 XLOG_NO_SHORT_MACROS 防宏冲突 + std::format）
g++ -std=c++20 -DXLOG_NO_SHORT_MACROS main.cpp -I third_party/Xlog/c/include -L third_party/Xlog/c/lib -lXlog -o app_cpp
```

### 3.3 Rust 离线接入

```toml
# 方式 A：本地路径依赖
[dependencies]
Xlog-rust = { path = "../Xlog-rust" }

# 方式 B：离线 Vendor 镜像（cargo vendor）
# 在联网机执行 cargo vendor 后将 vendor/ 打包入内网并在 .cargo/config.toml 指定 source.vendored-sources
```

---

## 4. 常用开发与调试命令速查

```bash
# 1. Rust 核心默认特性 + 无默认特性双模式测试
cargo test --all-targets
cargo test --no-default-features --all-targets

# 2. 全 Workspace Clippy 严格检查
cargo clippy --all-targets -- -D warnings
cargo clippy --no-default-features --all-targets -- -D warnings
cargo clippy --workspace --lib -- -D warnings

# 3. 运行 Rust 热路径微基准测试（--release）
cargo bench --bench HotPathBench

# 4. 运行 Rust 基础用法示例
cargo run --example BasicUsage
```

---

## 5. 跨平台（Linux / Windows / macOS）离线发布 CI 参考矩阵

如需通过 GitHub Actions 一次产出 Linux (`x86_64` / `aarch64`, `manylinux_2_28`)、Windows (`x64`)、macOS (`arm64` / `x86_64`) 全平台 C/C++ SDK 与 Python 离线 Wheel，可参考以下工作流配置（按需放置于 `.github/workflows/release.yml`）：

```yaml
name: Release Multi-Lang Dist
on:
  push:
    tags: ["v*"]
  workflow_dispatch:

jobs:
  build-c-sdk:
    strategy:
      matrix:
        include:
          - os: ubuntu-22.04
            target: x86_64-unknown-linux-gnu
            name: linux-x86_64
          - os: ubuntu-22.04
            target: aarch64-unknown-linux-gnu
            name: linux-aarch64
          - os: ubuntu-22.04
            target: armv7-unknown-linux-gnueabihf
            name: linux-armv7
          - os: windows-latest
            target: x86_64-pc-windows-msvc
            name: windows-x86_64
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          targets: ${{ matrix.target }}
      - run: cargo build -p xlog-c --release --target ${{ matrix.target }}
      - name: Stage C SDK
        shell: bash
        run: |
          mkdir -p dist/c/include dist/c/lib dist/c/cmake
          cp bindings/c/include/Xlog.h bindings/c/include/Xlog.hpp dist/c/include/
          cp bindings/c/cmake/XlogConfig.cmake dist/c/cmake/
          cp target/${{ matrix.target }}/release/*Xlog* dist/c/lib/ || true
      - uses: actions/upload-artifact@v4
        with:
          name: Xlog-c-${{ matrix.name }}
          path: dist/c

  build-python-wheels:
    strategy:
      matrix:
        include:
          - os: ubuntu-22.04
            target: x86_64
            manylinux: "2_28"
          - os: ubuntu-22.04
            target: aarch64
            manylinux: "2_28"
          - os: ubuntu-22.04
            target: armv7
            manylinux: "2_28"
          - os: windows-latest
            target: x64
            manylinux: ""
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: PyO3/maturin-action@v1
        with:
          working-directory: bindings/python
          target: ${{ matrix.target }}
          args: --release --out dist/python
          manylinux: ${{ matrix.manylinux }}
      - uses: actions/upload-artifact@v4
        with:
          name: Xlog-wheels-${{ matrix.os }}-${{ matrix.target }}
          path: bindings/python/dist/python/*.whl
```
