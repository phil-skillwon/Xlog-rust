#![allow(non_snake_case)]
//! Python 原生扩展模块（`Xlog._native`，基于 PyO3 + `abi3-py39` 稳定 ABI）。
//!
//! # 核心设计
//! 1. **GIL 友好**：所有涉及文件读写、YAML 解析、配置热重载、刷盘和 `log4rs` 日志输出的操作均通过
//!    `py.detach(...)` 释放 GIL，避免磁盘 I/O 阻塞其他 Python 线程；
//! 2. **64 分片无锁判定状态表**：按 8 字节分块双 64 位混合指纹分片并直接内联存储 `AtomicU64`，
//!    零 `Arc` 分配、零引用计数写、零 `SipHash` 二次哈希，并设置单分片上限防止误传无界动态 `key` 引起内存泄漏；
//! 3. **可复用原生门控对象**：提供 `Once`、`SkipFirst`、`Throttle`、`SkipFirstThrottle` 四个内联
//!    `AtomicU64` 的 Rust `#[pyclass]`，高频循环可彻底绕过栈帧提取与哈希查找。

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

use Xlog::__private::log::{self, Level, Metadata};
use Xlog::Runtime::{
    STATE_UNSEEN, once_u64_should_log, skipfirst_throttle_commit, skipfirst_throttle_precheck,
    skipfirst_u64_should_log, throttle_commit, throttle_precheck,
};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;

const DEFAULT_TARGET: &str = "Xlog";
const NUM_SHARDS: usize = 64;
const MAX_ENTRIES_PER_SHARD: usize = 16_384;

const KIND_ONCE: u8 = 1;
const KIND_SKIPFIRST: u8 = 2;
const KIND_THROTTLE: u8 = 3;
const KIND_SKIPFIRST_THROTTLE: u8 = 4;

/// 零开销直通哈希器：`(k1, k2)` 已通过双 64 位分块混合器充分打散，
/// 分片索引使用 `k1 & 63`，哈希桶直接使用完全独立的 `k2`，免去标准 `SipHash-1-3` 二次哈希开销。
#[derive(Default)]
struct PairIdentityHasher(u64);

impl Hasher for PairIdentityHasher
{
    #[inline]
    fn finish(&self) -> u64
    {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8])
    {
        for &b in bytes
        {
            self.0 = self.0.rotate_left(5) ^ u64::from(b);
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64)
    {
        // `(k1, k2)` 会顺序写入 k1 再写入 k2，最终保留独立的 k2 作为桶哈希
        self.0 = i;
    }
}

type Fingerprint = (u64, u64);
type ShardMap = RwLock<HashMap<Fingerprint, AtomicU64, BuildHasherDefault<PairIdentityHasher>>>;

struct CallsiteRegistry
{
    shards: Box<[ShardMap]>,
}

impl CallsiteRegistry
{
    fn new() -> Self
    {
        let shards = (0..NUM_SHARDS)
            .map(|_| RwLock::new(HashMap::with_hasher(BuildHasherDefault::default())))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self { shards }
    }

    /// 零 `Arc` 堆分配、零引用计数原子写的热路径评估：
    /// 命中时在共享读锁内直接操作内联 `AtomicU64`；仅首次缺失时短暂加写锁插入后立即评估。
    fn eval_for<F>(&self, fingerprint: Fingerprint, f: F) -> bool
    where F: FnOnce(&AtomicU64) -> bool
    {
        let idx = (fingerprint.0 as usize) & (NUM_SHARDS - 1);
        let shard = &self.shards[idx];
        {
            let guard = shard
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(state) = guard.get(&fingerprint)
            {
                return f(state);
            }
        }
        let mut guard = shard
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(state) = guard.get(&fingerprint)
        {
            return f(state);
        }
        if guard.len() >= MAX_ENTRIES_PER_SHARD
        {
            // 防御性清理：避免误传无界随机 key 导致 OOM
            guard.clear();
        }
        let state = guard
            .entry(fingerprint)
            .or_insert_with(|| AtomicU64::new(STATE_UNSEEN));
        f(state)
    }

    fn clear(&self)
    {
        for shard in self.shards.iter()
        {
            let mut guard = shard
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.clear();
        }
    }
}

static REGISTRY: OnceLock<CallsiteRegistry> = OnceLock::new();

#[inline]
fn registry() -> &'static CallsiteRegistry
{
    REGISTRY.get_or_init(CallsiteRegistry::new)
}

/// 8 字节分块双 64 位非加密混合器（纯 `u64` 运算，零 `u128` 乘法 —— 在 32 位 `armv7` 上
/// 彻底消除 libgcc `__multi3` 软乘调用，同时产出 128-bit 独立双半指纹 `(k1, k2)`）。
#[inline]
fn mix64_word(mut h: u64, word: u64, mul: u64) -> u64
{
    h ^= word;
    h = h.rotate_left(27).wrapping_mul(mul);
    h ^ (h >> 33)
}

#[inline]
fn mix_bytes_128(mut h1: u64, mut h2: u64, bytes: &[u8]) -> Fingerprint
{
    const M1: u64 = 0x517c_c1b7_2722_0a95;
    const M2: u64 = 0x9e37_79b9_7f4a_7c15;

    let (chunks, rem) = bytes.as_chunks::<8>();
    for chunk in chunks
    {
        let w = u64::from_le_bytes(*chunk);
        h1 = mix64_word(h1, w, M1);
        h2 = mix64_word(h2, w.rotate_left(17), M2);
    }

    if !rem.is_empty()
    {
        let mut tail = [0u8; 8];
        tail[..rem.len()].copy_from_slice(rem);
        let w = u64::from_le_bytes(tail) ^ ((rem.len() as u64) << 56);
        h1 = mix64_word(h1, w, M1);
        h2 = mix64_word(h2, w.rotate_left(17), M2);
    }

    // 终态雪崩，确保 len 与尾部差异均匀扩散至全部 128 位
    let len_u64 = bytes.len() as u64;
    h1 = mix64_word(h1, len_u64, M1);
    h2 = mix64_word(h2, len_u64 ^ h1, M2);
    (h1, h2)
}

#[inline]
fn fingerprint_frame(kind: u8, code_id: u64, firstlineno: i32, lasti: i32) -> Fingerprint
{
    const S1: u64 = 0x6c62_272e_07bb_0142;
    const S2: u64 = 0x62b8_2175_6295_c58d;
    const M1: u64 = 0x517c_c1b7_2722_0a95;
    const M2: u64 = 0x9e37_79b9_7f4a_7c15;
    // 纯整数无损编码 (code_id, firstlineno, lasti, kind)：零字符串拷贝与哈希，同时精准区分同行多 lambda
    let loc_word = (u64::from(firstlineno.cast_unsigned()) << 32) | u64::from(lasti.cast_unsigned());
    let tag_word = 0xF100_u64 | u64::from(kind);
    let h1 = mix64_word(
        mix64_word(mix64_word(S1, code_id, M1), loc_word, M1),
        tag_word,
        M1,
    );
    let h2 = mix64_word(
        mix64_word(
            mix64_word(S2, loc_word.rotate_left(31), M2),
            code_id.rotate_left(17),
            M2,
        ),
        tag_word ^ h1,
        M2,
    );
    (h1, h2)
}

#[inline]
fn fingerprint_key(kind: u8, key: &str) -> Fingerprint
{
    const S1: u64 = 0x243f_6a88_85a3_08d3;
    const S2: u64 = 0x1319_8a2e_0370_7344;
    let tag = 0xE200_u64 | u64::from(kind);
    let h1 = mix64_word(S1, tag, 0x517c_c1b7_2722_0a95);
    let h2 = mix64_word(S2, tag.rotate_left(19), 0x9e37_79b9_7f4a_7c15);
    mix_bytes_128(h1, h2, key.as_bytes())
}

#[inline]
fn level_from_i32(level: i32) -> Option<Level>
{
    match level
    {
        1 => Some(Level::Error),
        2 => Some(Level::Warn),
        3 => Some(Level::Info),
        4 => Some(Level::Debug),
        5 => Some(Level::Trace),
        _ => None,
    }
}

#[inline]
fn is_target_enabled(lvl: Level, target: Option<&str>) -> bool
{
    if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
    {
        return false;
    }
    let t = target.unwrap_or(DEFAULT_TARGET);
    let meta = Metadata::builder().level(lvl).target(t).build();
    log::logger().enabled(&meta)
}

#[inline]
fn evaluate_gate(
    state: &AtomicU64,
    kind: u8,
    lvl: Level,
    target: Option<&str>,
    period_ms: u64,
) -> bool
{
    match kind
    {
        KIND_ONCE =>
        {
            if state.load(Ordering::Relaxed) != STATE_UNSEEN
            {
                return false;
            }
            if !is_target_enabled(lvl, target)
            {
                return false;
            }
            once_u64_should_log(state)
        }
        KIND_SKIPFIRST =>
        {
            if !is_target_enabled(lvl, target)
            {
                return false;
            }
            skipfirst_u64_should_log(state)
        }
        KIND_THROTTLE =>
        {
            if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
            {
                return false;
            }
            if period_ms == 0
            {
                return is_target_enabled(lvl, target);
            }
            let Some(hint) = throttle_precheck(state, period_ms)
            else
            {
                return false;
            };
            if !is_target_enabled(lvl, target)
            {
                return false;
            }
            throttle_commit(state, hint, period_ms)
        }
        KIND_SKIPFIRST_THROTTLE =>
        {
            if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
            {
                return false;
            }
            let Some(hint) = skipfirst_throttle_precheck(state, period_ms)
            else
            {
                return false;
            };
            if !is_target_enabled(lvl, target)
            {
                return false;
            }
            skipfirst_throttle_commit(state, hint, period_ms)
        }
        _ => false,
    }
}

#[pyfunction]
fn version() -> &'static str
{
    env!("CARGO_PKG_VERSION")
}

#[pyfunction]
fn init_file(py: Python<'_>, path: String) -> PyResult<()>
{
    py.detach(move || Xlog::init_file(&path).map_err(|e| e.to_string()))
        .map_err(PyRuntimeError::new_err)
}

#[pyfunction]
fn init_from_yaml_str(py: Python<'_>, yaml_str: String) -> PyResult<()>
{
    py.detach(move || Xlog::init_from_yaml_str(&yaml_str).map_err(|e| e.to_string()))
        .map_err(PyRuntimeError::new_err)
}

#[pyfunction]
fn reload_file(py: Python<'_>, path: String) -> PyResult<()>
{
    py.detach(move || Xlog::reload_file(&path).map_err(|e| e.to_string()))
        .map_err(PyRuntimeError::new_err)
}

#[pyfunction]
fn reload_from_yaml_str(py: Python<'_>, yaml_str: String) -> PyResult<()>
{
    py.detach(move || Xlog::reload_from_yaml_str(&yaml_str).map_err(|e| e.to_string()))
        .map_err(PyRuntimeError::new_err)
}

#[pyfunction]
fn flush(py: Python<'_>)
{
    py.detach(Xlog::flush);
}

#[pyfunction]
fn is_initialized() -> bool
{
    Xlog::is_initialized()
}

#[pyfunction]
fn max_level_allows(level: i32) -> bool
{
    match level_from_i32(level)
    {
        Some(lvl) => lvl <= log::STATIC_MAX_LEVEL && lvl <= log::max_level(),
        None => false,
    }
}

#[pyfunction]
#[pyo3(signature = (level, target=None))]
fn is_enabled(level: i32, target: Option<&str>) -> bool
{
    match level_from_i32(level)
    {
        Some(lvl) => is_target_enabled(lvl, target),
        None => false,
    }
}

#[pyfunction]
#[pyo3(signature = (level, msg, target=None, file=None, line=None))]
fn log_raw(
    py: Python<'_>,
    level: i32,
    msg: &str,
    target: Option<&str>,
    file: Option<&str>,
    line: Option<u32>,
)
{
    let Some(lvl) = level_from_i32(level)
    else
    {
        return;
    };
    if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
    {
        return;
    }
    let t = target.unwrap_or(DEFAULT_TARGET);
    let line_opt = line.filter(|&l| l != 0);
    py.detach(|| {
        let meta = Metadata::builder().level(lvl).target(t).build();
        // 直接委托 log4rs::Logger::log（其内部自带 enabled 判定，避免热路径 3× ArcSwap 查找）
        log::logger().log(
            &log::Record::builder()
                .metadata(meta)
                .args(format_args!("{msg}"))
                .module_path(Some(t))
                .file(file)
                .line(line_opt)
                .build(),
        );
    });
}

#[pyfunction]
#[pyo3(signature = (kind, level, code_id, firstlineno, lasti, period_ms=0, target=None))]
fn should_log_frame(
    kind: u8,
    level: i32,
    code_id: u64,
    firstlineno: i32,
    lasti: i32,
    period_ms: u64,
    target: Option<&str>,
) -> bool
{
    let Some(lvl) = level_from_i32(level)
    else
    {
        return false;
    };
    if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
    {
        return false;
    }
    if kind == KIND_THROTTLE && period_ms == 0
    {
        return is_target_enabled(lvl, target);
    }
    let fp = fingerprint_frame(kind, code_id, firstlineno, lasti);
    registry().eval_for(fp, |state| evaluate_gate(state, kind, lvl, target, period_ms))
}

#[pyfunction]
#[pyo3(signature = (kind, level, key, period_ms=0, target=None))]
fn should_log_key(
    kind: u8,
    level: i32,
    key: &str,
    period_ms: u64,
    target: Option<&str>,
) -> bool
{
    let Some(lvl) = level_from_i32(level)
    else
    {
        return false;
    };
    if lvl > log::STATIC_MAX_LEVEL || lvl > log::max_level()
    {
        return false;
    }
    if kind == KIND_THROTTLE && period_ms == 0
    {
        return is_target_enabled(lvl, target);
    }
    let fp = fingerprint_key(kind, key);
    registry().eval_for(fp, |state| evaluate_gate(state, kind, lvl, target, period_ms))
}

#[pyfunction]
fn reset_callsites()
{
    registry().clear();
}

/// 可复用无锁 `ONCE` 门控对象（高频热循环中可彻底避免栈帧提取与哈希查找）。
#[pyclass(frozen)]
struct Once
{
    state: AtomicU64,
}

#[pymethods]
impl Once
{
    #[new]
    fn new() -> Self
    {
        Self {
            state: AtomicU64::new(STATE_UNSEEN),
        }
    }

    #[pyo3(signature = (level=3, target=None))]
    fn should_log(&self, level: i32, target: Option<&str>) -> bool
    {
        match level_from_i32(level)
        {
            Some(lvl) => evaluate_gate(&self.state, KIND_ONCE, lvl, target, 0),
            None => false,
        }
    }

    fn reset(&self)
    {
        self.state.store(STATE_UNSEEN, Ordering::Release);
    }
}

/// 可复用无锁 `SKIPFIRST` 门控对象。
#[pyclass(frozen)]
struct SkipFirst
{
    state: AtomicU64,
}

#[pymethods]
impl SkipFirst
{
    #[new]
    fn new() -> Self
    {
        Self {
            state: AtomicU64::new(STATE_UNSEEN),
        }
    }

    #[pyo3(signature = (level=3, target=None))]
    fn should_log(&self, level: i32, target: Option<&str>) -> bool
    {
        match level_from_i32(level)
        {
            Some(lvl) => evaluate_gate(&self.state, KIND_SKIPFIRST, lvl, target, 0),
            None => false,
        }
    }

    fn reset(&self)
    {
        self.state.store(STATE_UNSEEN, Ordering::Release);
    }
}

/// 可复用无锁单调时钟 `THROTTLE` 门控对象。
#[pyclass(frozen)]
struct Throttle
{
    period_ms: u64,
    state: AtomicU64,
}

#[pymethods]
impl Throttle
{
    #[new]
    fn new(period_ms: u64) -> Self
    {
        Self {
            period_ms,
            state: AtomicU64::new(STATE_UNSEEN),
        }
    }

    #[getter]
    fn period_ms(&self) -> u64
    {
        self.period_ms
    }

    #[pyo3(signature = (level=3, target=None, period_ms=None))]
    fn should_log(&self, level: i32, target: Option<&str>, period_ms: Option<u64>) -> bool
    {
        match level_from_i32(level)
        {
            Some(lvl) => evaluate_gate(
                &self.state,
                KIND_THROTTLE,
                lvl,
                target,
                period_ms.unwrap_or(self.period_ms),
            ),
            None => false,
        }
    }

    fn reset(&self)
    {
        self.state.store(STATE_UNSEEN, Ordering::Release);
    }
}

/// 可复用无锁单原子 `SKIPFIRST_THROTTLE` 门控对象。
#[pyclass(frozen)]
struct SkipFirstThrottle
{
    period_ms: u64,
    state: AtomicU64,
}

#[pymethods]
impl SkipFirstThrottle
{
    #[new]
    fn new(period_ms: u64) -> Self
    {
        Self {
            period_ms,
            state: AtomicU64::new(STATE_UNSEEN),
        }
    }

    #[getter]
    fn period_ms(&self) -> u64
    {
        self.period_ms
    }

    #[pyo3(signature = (level=3, target=None, period_ms=None))]
    fn should_log(&self, level: i32, target: Option<&str>, period_ms: Option<u64>) -> bool
    {
        match level_from_i32(level)
        {
            Some(lvl) => evaluate_gate(
                &self.state,
                KIND_SKIPFIRST_THROTTLE,
                lvl,
                target,
                period_ms.unwrap_or(self.period_ms),
            ),
            None => false,
        }
    }

    fn reset(&self)
    {
        self.state.store(STATE_UNSEEN, Ordering::Release);
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()>
{
    m.add("LEVEL_OFF", 0i32)?;
    m.add("LEVEL_ERROR", 1i32)?;
    m.add("LEVEL_WARN", 2i32)?;
    m.add("LEVEL_INFO", 3i32)?;
    m.add("LEVEL_DEBUG", 4i32)?;
    m.add("LEVEL_TRACE", 5i32)?;

    m.add("KIND_ONCE", KIND_ONCE)?;
    m.add("KIND_SKIPFIRST", KIND_SKIPFIRST)?;
    m.add("KIND_THROTTLE", KIND_THROTTLE)?;
    m.add("KIND_SKIPFIRST_THROTTLE", KIND_SKIPFIRST_THROTTLE)?;

    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(init_file, m)?)?;
    m.add_function(wrap_pyfunction!(init_from_yaml_str, m)?)?;
    m.add_function(wrap_pyfunction!(reload_file, m)?)?;
    m.add_function(wrap_pyfunction!(reload_from_yaml_str, m)?)?;
    m.add_function(wrap_pyfunction!(flush, m)?)?;
    m.add_function(wrap_pyfunction!(is_initialized, m)?)?;
    m.add_function(wrap_pyfunction!(max_level_allows, m)?)?;
    m.add_function(wrap_pyfunction!(is_enabled, m)?)?;
    m.add_function(wrap_pyfunction!(log_raw, m)?)?;
    m.add_function(wrap_pyfunction!(should_log_frame, m)?)?;
    m.add_function(wrap_pyfunction!(should_log_key, m)?)?;
    m.add_function(wrap_pyfunction!(reset_callsites, m)?)?;

    m.add_class::<Once>()?;
    m.add_class::<SkipFirst>()?;
    m.add_class::<Throttle>()?;
    m.add_class::<SkipFirstThrottle>()?;
    Ok(())
}
