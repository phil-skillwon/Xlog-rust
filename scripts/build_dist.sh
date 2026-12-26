#!/usr/bin/env bash
set -euo pipefail

# One-click build and offline packaging script for Xlog-rust (Rust + C/C++ + Python).
#
# Supported targets:
#   x86_64-unknown-linux-gnu      (Linux x86_64)
#   x86_64-pc-windows-msvc        (Windows x86_64 MSVC)
#   x86_64-pc-windows-gnu         (Windows x86_64 MinGW)
#   aarch64-unknown-linux-gnu     (Linux aarch64)
#   armv7-unknown-linux-gnueabihf (Linux armv7)
#
# Outputs:
#   dist/c/include/{Xlog.h,Xlog.hpp}
#   dist/c/lib/{libXlog.so,libXlog.a}   (or platform equivalents)
#   dist/c/cmake/XlogConfig.cmake
#   dist/python/xlog-*-cp39-abi3-*.whl
#
# Usage:
#   ./scripts/build_dist.sh [--verify] [--skip-c] [--skip-python] [--target <TRIPLE>]

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

VERIFY=0
BUILD_C=1
BUILD_PY=1
TARGET_TRIPLE=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --verify) VERIFY=1; shift ;;
        --skip-c) BUILD_C=0; shift ;;
        --skip-python) BUILD_PY=0; shift ;;
        --target)
            TARGET_TRIPLE="${2:-}"
            if [[ -z "$TARGET_TRIPLE" ]]; then
                echo "ERROR: --target requires a Rust target triple" >&2
                exit 2
            fi
            shift 2
            ;;
        -h|--help)
            sed -n '3,21p' "$0"
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

VERSION="$(awk -F'"' '/^version *=/{print $2; exit}' Cargo.toml)"
HOST_OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
HOST_ARCH="$(uname -m)"

if [[ -n "$TARGET_TRIPLE" ]]; then
    TARGET_LABEL="$TARGET_TRIPLE"
    CARGO_TARGET_ARGS=(--target "$TARGET_TRIPLE")
    RELEASE_DIR="${ROOT_DIR}/target/${TARGET_TRIPLE}/release"
    IS_HOST_TARGET=0
else
    TARGET_LABEL="${HOST_OS}-${HOST_ARCH}"
    CARGO_TARGET_ARGS=()
    RELEASE_DIR="${ROOT_DIR}/target/release"
    IS_HOST_TARGET=1
fi

echo "=== Building Xlog-rust v${VERSION} (${TARGET_LABEL}) ==="

if [[ "$VERIFY" -eq 1 && "$IS_HOST_TARGET" -eq 1 ]]; then
    echo "[1/4] Running Rust core tests & clippy..."
    cargo test --all-targets
    cargo test --no-default-features --all-targets
    cargo clippy --all-targets -- -D warnings
    cargo clippy --no-default-features --all-targets -- -D warnings
    cargo clippy --workspace --lib -- -D warnings
elif [[ "$VERIFY" -eq 1 ]]; then
    echo "[1/4] Running cross-target clippy for ${TARGET_TRIPLE}..."
    cargo clippy --workspace --lib ${CARGO_TARGET_ARGS[@]+"${CARGO_TARGET_ARGS[@]}"} -- -D warnings
fi

if [[ "$BUILD_C" -eq 1 ]]; then
    echo "[2/4] Building C/C++ C-ABI dynamic & static libraries..."
    cargo build -p xlog-c --release ${CARGO_TARGET_ARGS[@]+"${CARGO_TARGET_ARGS[@]}"}

    DIST_C="${ROOT_DIR}/dist/c"
    rm -rf "$DIST_C"
    mkdir -p "${DIST_C}/include" "${DIST_C}/lib" "${DIST_C}/cmake"

    cp bindings/c/include/Xlog.h "${DIST_C}/include/"
    cp bindings/c/include/Xlog.hpp "${DIST_C}/include/"
    cp bindings/c/cmake/XlogConfig.cmake "${DIST_C}/cmake/"

    case "$TARGET_LABEL" in
        *darwin*)
            cp "${RELEASE_DIR}/libXlog.dylib" "${DIST_C}/lib/"
            cp "${RELEASE_DIR}/libXlog.a" "${DIST_C}/lib/"
            ;;
        *windows-gnu*|*mingw*)
            cp "${RELEASE_DIR}/Xlog.dll" "${DIST_C}/lib/"
            cp "${RELEASE_DIR}/libXlog.a" "${DIST_C}/lib/"
            if [[ -f "${RELEASE_DIR}/libXlog.dll.a" ]]; then
                cp "${RELEASE_DIR}/libXlog.dll.a" "${DIST_C}/lib/"
            fi
            ;;
        *windows*|*msvc*|*cygwin*)
            cp "${RELEASE_DIR}/Xlog.dll" "${DIST_C}/lib/"
            cp "${RELEASE_DIR}/Xlog.lib" "${DIST_C}/lib/"
            if [[ -f "${RELEASE_DIR}/Xlog.dll.lib" ]]; then
                cp "${RELEASE_DIR}/Xlog.dll.lib" "${DIST_C}/lib/"
            fi
            ;;
        *)
            cp "${RELEASE_DIR}/libXlog.so" "${DIST_C}/lib/"
            cp "${RELEASE_DIR}/libXlog.a" "${DIST_C}/lib/"
            ;;
    esac

    TARBALL="${ROOT_DIR}/dist/Xlog-c-${VERSION}-${TARGET_LABEL}.tar.gz"
    tar -C "${ROOT_DIR}/dist" -czf "$TARBALL" c
    echo "    Packaged C/C++ SDK -> ${DIST_C} and ${TARBALL}"

    if [[ "$VERIFY" -eq 1 && "$IS_HOST_TARGET" -eq 1 && "$HOST_OS" == "linux" ]]; then
        echo "    Verifying C99/C11/C++17/C++20 against dist/c..."
        TMP_BIN_DIR="$(mktemp -d)"
        trap 'rm -rf "$TMP_BIN_DIR"' EXIT
        gcc -std=c99 -Wall -Wextra -Wpedantic -Wshadow -Wconversion -Wundef -Wstrict-prototypes -Wformat=2 -Werror -I "${DIST_C}/include" bindings/c/tests/test_c_api.c -L "${DIST_C}/lib" -lXlog -o "${TMP_BIN_DIR}/test_c_shared"
        LD_LIBRARY_PATH="${DIST_C}/lib" "${TMP_BIN_DIR}/test_c_shared"

        gcc -std=c11 -Wall -Wextra -Wpedantic -Wshadow -Wconversion -Wundef -Wstrict-prototypes -Wformat=2 -Werror -DXLOG_STATIC -I "${DIST_C}/include" bindings/c/tests/test_c_api.c "${DIST_C}/lib/libXlog.a" -lpthread -ldl -lm -o "${TMP_BIN_DIR}/test_c_static"
        "${TMP_BIN_DIR}/test_c_static"

        g++ -std=c++17 -Wall -Wextra -Wpedantic -Wshadow -Wconversion -Wundef -Wformat=2 -Wold-style-cast -Werror -I "${DIST_C}/include" bindings/c/tests/test_cpp_api.cpp -L "${DIST_C}/lib" -lXlog -o "${TMP_BIN_DIR}/test_cpp_shared"
        LD_LIBRARY_PATH="${DIST_C}/lib" "${TMP_BIN_DIR}/test_cpp_shared"

        g++ -std=c++20 -Wall -Wextra -Wpedantic -Wshadow -Wconversion -Wundef -Wformat=2 -Wold-style-cast -Werror -DXLOG_STATIC -I "${DIST_C}/include" bindings/c/tests/test_cpp_api.cpp "${DIST_C}/lib/libXlog.a" -lpthread -ldl -lm -o "${TMP_BIN_DIR}/test_cpp_static"
        "${TMP_BIN_DIR}/test_cpp_static"
        rm -rf "$TMP_BIN_DIR"
        trap - EXIT
    fi
fi

if [[ "$BUILD_PY" -eq 1 ]]; then
    echo "[3/4] Building Python abi3-py39 offline wheel..."
    if [[ -x "${ROOT_DIR}/.venv/bin/maturin" ]]; then
        MATURIN="${ROOT_DIR}/.venv/bin/maturin"
        VENV_PIP="${ROOT_DIR}/.venv/bin/pip"
        VENV_PY="${ROOT_DIR}/.venv/bin/python"
    elif command -v maturin >/dev/null 2>&1; then
        MATURIN="$(command -v maturin)"
        VENV_PIP=""
        VENV_PY=""
    else
        echo "ERROR: maturin not found. Create .venv and install maturin first." >&2
        exit 1
    fi

    DIST_PY="${ROOT_DIR}/dist/python"
    mkdir -p "$DIST_PY"
    if [[ "$IS_HOST_TARGET" -eq 1 ]]; then
        rm -f "${DIST_PY}"/*.whl
    fi
    "$MATURIN" build --release --manifest-path bindings/python/Cargo.toml ${CARGO_TARGET_ARGS[@]+"${CARGO_TARGET_ARGS[@]}"} --out "$DIST_PY"
    BUILT_WHL="$(ls -1t "${DIST_PY}"/*.whl | head -n 1)"
    echo "    Packaged Python wheel -> ${BUILT_WHL}"

    if [[ "$VERIFY" -eq 1 && "$IS_HOST_TARGET" -eq 1 && -n "$VENV_PIP" ]]; then
        echo "[4/4] Installing offline wheel into .venv and running Python tests..."
        "$VENV_PIP" install --force-reinstall --no-deps "$BUILT_WHL"
        "$VENV_PY" -m unittest discover -s bindings/python/tests -v
    fi
fi

echo "=== All requested build steps completed successfully ==="
ls -lh dist/ dist/c/include/ dist/c/lib/ dist/python/ 2>/dev/null || true
