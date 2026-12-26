//! `log4rs` 日志初始化、热重载与刷盘封装模块。
//!
//! 相比直接调用 `log4rs::init_raw_config` / `log4rs::init_file`，本模块做了四项关键加固：
//! 1. **根治 `max_level` 污染 BUG**：先原子完成 `log::set_boxed_logger`，确认注册成功后才更新全局
//!    `log::max_level`，避免重复初始化失败时覆盖正在运行的日志级别；
//! 2. **防重复初始化/未初始化重载误截断日志文件**：全生命周期在 `INIT_LOCK` 保护下先检验状态再
//!    解析构建 `Config`（避免失败调用提前打开/清空 `FileAppender` 文件，并防止并发 `reload_*` 乱序覆盖）；
//! 3. **托管全局 `Handle`**：严格分离 `init_*`（仅首次成功）与 `reload_*`（运行时无锁原子热重载），
//!    并提供 [`flush`]、[`is_initialized`]、[`handle`]；
//! 4. **严格错误校验 + `refresh_rate` 世代隔离与容错重试**：拒绝静默丢弃无效 appender，支持大小写
//!    `.yaml`/`.yml` 扩展名，仅在重载成功后推进 `mtime` 快照，并禁止 `0s` 周期忙等。

use std::error::Error as StdError;
#[cfg(feature = "yaml")]
use std::fs;
use std::path::Path;
#[cfg(feature = "yaml")]
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};
#[cfg(feature = "yaml")]
use std::thread;
#[cfg(feature = "yaml")]
use std::time::Instant;
use std::time::{Duration, SystemTime};

/// 重导出 `log4rs` 配置结构体、句柄与反序列化器。
pub use log4rs::Handle;
pub use log4rs::config::{Config, Deserializers, RawConfig};

/// 通用线程安全初始化/重载结果类型（与标准库 `?` 及任意自定义错误链天然兼容）。
pub type LogResult<T = ()> = std::result::Result<T, Box<dyn StdError + Send + Sync + 'static>>;

static INIT_LOCK: Mutex<()> = Mutex::new(());
static GLOBAL_HANDLE: OnceLock<Handle> = OnceLock::new();
static RELOAD_EPOCH: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());

fn bump_reload_epoch() -> u64
{
    let (lock, cvar) = &RELOAD_EPOCH;
    let mut guard = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = guard.wrapping_add(1);
    let next = *guard;
    cvar.notify_all();
    next
}

#[cfg(feature = "yaml")]
fn current_reload_epoch() -> u64
{
    let (lock, _) = &RELOAD_EPOCH;
    *lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 将 `RawConfig` 严格构建为 `log4rs::Config`（任何 appender 反序列化错误或配置校验错误均显式返回 `Err`）。
fn build_config_from_raw(raw_config: &RawConfig, deserializers: &Deserializers) -> LogResult<Config>
{
    let (appenders, errors) = raw_config.appenders_lossy(deserializers);
    if !errors.is_empty()
    {
        return Err(format!("Errors found when deserializing the config: {errors:#?}").into());
    }
    let config = Config::builder()
        .appenders(appenders)
        .loggers(raw_config.loggers())
        .build(raw_config.root())?;
    Ok(config)
}

#[cfg(feature = "yaml")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileFingerprint
{
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

#[cfg(feature = "yaml")]
fn file_fingerprint(meta: &fs::Metadata) -> FileFingerprint
{
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    FileFingerprint {
        modified: meta.modified().ok(),
        len: meta.len(),
        #[cfg(unix)]
        dev: meta.dev(),
        #[cfg(unix)]
        ino: meta.ino(),
    }
}

struct LoadedFileConfig
{
    config: Config,
    refresh_rate: Option<Duration>,
    source: Option<String>,
    #[cfg(feature = "yaml")]
    fingerprint: Option<FileFingerprint>,
    #[cfg(not(feature = "yaml"))]
    fingerprint: Option<SystemTime>,
}

/// 读取并解析配置文件（`.yaml`/`.yml` 忽略大小写在启用 `yaml` feature 时严格校验并提取 `refresh_rate`；
/// 其他格式回退到 `log4rs::config::load_config_file`）。
fn load_file_config(path: &Path, deserializers: &Deserializers) -> LogResult<LoadedFileConfig>
{
    #[cfg(feature = "yaml")]
    {
        let is_yaml = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"));
        if is_yaml
        {
            // 先采元数据指纹再读文件内容，杜绝 read 与 stat 之间发生写更新导致新版本指纹配旧内容而永久漏重载的 TOCTOU 窗口
            let fingerprint = fs::metadata(path).ok().map(|m| file_fingerprint(&m));
            let source = fs::read_to_string(path)?;
            let raw_config = serde_yaml::from_str::<RawConfig>(&source)?;
            let refresh_rate = raw_config.refresh_rate().filter(|d| !d.is_zero());
            let config = build_config_from_raw(&raw_config, deserializers)?;
            return Ok(LoadedFileConfig
            {
                config,
                refresh_rate,
                source: Some(source),
                fingerprint,
            });
        }
    }

    let config = log4rs::config::load_config_file(path, deserializers.clone())
        .map_err(|err| -> Box<dyn StdError + Send + Sync + 'static> { err.to_string().into() })?;
    Ok(LoadedFileConfig
    {
        config,
        refresh_rate: None,
        source: None,
        fingerprint: None,
    })
}

#[cfg(feature = "yaml")]
fn wait_until_next_poll_or_cancelled(epoch: u64, duration: Duration) -> bool
{
    let (lock, cvar) = &RELOAD_EPOCH;
    let deadline = Instant::now().checked_add(duration);
    let mut guard = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    loop
    {
        if *guard != epoch
        {
            return false;
        }
        let Some(end) = deadline
        else
        {
            guard = cvar
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            continue;
        };
        let now = Instant::now();
        if now >= end
        {
            return true;
        }
        let (next_guard, wait_res) = cvar
            .wait_timeout(guard, end.saturating_duration_since(now))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard = next_guard;
        if *guard != epoch
        {
            return false;
        }
        if wait_res.timed_out()
        {
            return true;
        }
    }
}

#[cfg(feature = "yaml")]
fn spawn_yaml_reloader(
    epoch: u64,
    path: PathBuf,
    mut rate: Duration,
    mut last_source: String,
    mut last_fp: Option<FileFingerprint>,
    deserializers: Deserializers,
    handle: Handle,
)
{
    if rate.is_zero()
    {
        return;
    }
    let _ = thread::Builder::new()
        .name("xlog-refresh".to_owned())
        .spawn(move || {
            loop
            {
                if !wait_until_next_poll_or_cancelled(epoch, rate)
                {
                    break;
                }
                let current_fp = if let Some(prev_fp) = last_fp
                    && prev_fp.modified.is_some()
                {
                    match fs::metadata(&path)
                    {
                        Ok(meta) =>
                        {
                            let cur_fp = file_fingerprint(&meta);
                            if cur_fp == prev_fp
                            {
                                continue;
                            }
                            Some(cur_fp)
                        }
                        Err(e) =>
                        {
                            eprintln!("Xlog refresh metadata error ({}): {e}", path.display());
                            continue;
                        }
                    }
                }
                else
                {
                    // 嵌入式/虚拟文件系统不支持 mtime 时，直接回退到内容比对
                    None
                };
                let source = match fs::read_to_string(&path)
                {
                    Ok(s) => s,
                    Err(e) =>
                    {
                        eprintln!("Xlog refresh read error ({}): {e}", path.display());
                        continue;
                    }
                };
                if source == last_source
                {
                    // 文件内容未变，仅更新元数据快照避免重复读取
                    last_fp = current_fp;
                    continue;
                }
                let raw_config = match serde_yaml::from_str::<RawConfig>(&source)
                {
                    Ok(cfg) => cfg,
                    Err(e) =>
                    {
                        // 注意：解析失败（例如编辑器半写）绝不更新 last_fp，确保下轮可重试！
                        eprintln!("Xlog refresh parse error ({}): {e}", path.display());
                        continue;
                    }
                };
                let next_rate = raw_config.refresh_rate().filter(|d| !d.is_zero());
                let _guard = INIT_LOCK
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if current_reload_epoch() != epoch
                {
                    break;
                }
                let config = match build_config_from_raw(&raw_config, &deserializers)
                {
                    Ok(cfg) => cfg,
                    Err(e) =>
                    {
                        eprintln!("Xlog refresh build error ({}): {e}", path.display());
                        continue;
                    }
                };
                last_source = source;
                last_fp = current_fp;
                handle.set_config(config);
                match next_rate
                {
                    Some(next) => rate = next,
                    None => break,
                }
            }
        });
}

fn ensure_not_initialized() -> LogResult
{
    if GLOBAL_HANDLE.get().is_some()
    {
        return Err(
            "Xlog logger has already been initialized; use reload_* to update configuration".into(),
        );
    }
    Ok(())
}

fn get_initialized_handle() -> LogResult<&'static Handle>
{
    GLOBAL_HANDLE
        .get()
        .ok_or_else(|| "Xlog logger has not been initialized yet; call init_* first".into())
}

fn register_logger_locked(config: Config) -> LogResult<Handle>
{
    let logger = log4rs::Logger::new(config);
    let max_level = logger.max_log_level();
    let handle = logger.handle();
    // 关键修复：先尝试注册全局 logger，成功后再更新 max_level，杜绝重复 init 失败污染全局级别。
    log::set_boxed_logger(Box::new(logger))?;
    log::set_max_level(max_level);
    let _ = GLOBAL_HANDLE.set(handle.clone());
    Ok(handle)
}

/// 判断全局 `Xlog` 日志器是否已通过本模块完成初始化。
#[must_use]
pub fn is_initialized() -> bool
{
    GLOBAL_HANDLE.get().is_some()
}

/// 获取全局 `log4rs::Handle` 克隆（尚未初始化时返回 `None`）。
#[must_use]
pub fn handle() -> Option<Handle>
{
    GLOBAL_HANDLE.get().cloned()
}

/// 刷新当前全局日志器关联的全部 appender 缓冲区。
///
/// 注：`log4rs` 内置的 `console`/`file`/`rolling_file` appender 每次写入均已自动刷盘，常规场景可省略；
/// 当通过 [`init_config`] 或 [`init_file_with_deserializers`] 挂载自定义缓冲/异步 appender 时，
/// 建议在进程退出、崩溃钩子或关键节点前调用。
pub fn flush()
{
    log::logger().flush();
}

/// 使用已构建好的 `log4rs::Config` 完成全局日志器首次初始化并托管 `Handle`。
///
/// # Errors
/// 当全局日志器已被初始化（无论由 `Xlog` 还是其他日志库注册）时返回错误，且**绝不修改**当前生效的 `max_level`。
pub fn init_config(config: Config) -> LogResult
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ensure_not_initialized()?;
    let _ = register_logger_locked(config)?;
    Ok(())
}

/// 封装 `log4rs::init_raw_config`（使用默认 `Deserializers` 严格校验并托管全局 `Handle`）。
///
/// # Errors
/// 当 `raw_config` 无法构造成有效 `log4rs` 日志器或全局日志器已被初始化时返回错误（重复初始化不会打开/截断日志文件）。
#[allow(clippy::needless_pass_by_value)]
pub fn init_raw_config(raw_config: RawConfig) -> LogResult
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ensure_not_initialized()?;
    let config = build_config_from_raw(&raw_config, &Deserializers::default())?;
    let _ = register_logger_locked(config)?;
    Ok(())
}

/// 从 YAML 配置字符串一步反序列化并初始化 `log4rs`（内部委托 [`init_raw_config`]）。
///
/// # Errors
/// 当 YAML 文本解析失败、配置校验失败或全局日志器已被初始化时返回错误。
#[cfg(feature = "yaml")]
pub fn init_from_yaml_str(yaml_str: &str) -> LogResult
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ensure_not_initialized()?;
    let raw_config = serde_yaml::from_str::<RawConfig>(yaml_str)?;
    let config = build_config_from_raw(&raw_config, &Deserializers::default())?;
    let _ = register_logger_locked(config)?;
    Ok(())
}

/// 从配置文件初始化 `log4rs`（使用默认 `Deserializers`）。
///
/// # Errors
/// 当配置文件读取、解析、构造或全局日志器初始化失败时返回错误。
pub fn init_file<P>(path: P) -> LogResult
where P: AsRef<Path>
{
    init_file_with_deserializers(path, Deserializers::default())
}

/// 从配置文件初始化 `log4rs`（允许传入自定义 `Deserializers`，支持 YAML `refresh_rate` 自动热重载）。
///
/// # Errors
/// 当配置文件读取、解析、构造或全局日志器初始化失败时返回错误（重复初始化不会提前打开/截断日志文件）。
pub fn init_file_with_deserializers<P>(path: P, deserializers: Deserializers) -> LogResult
where P: AsRef<Path>
{
    let path_ref = path.as_ref();
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ensure_not_initialized()?;

    let LoadedFileConfig {
        config,
        refresh_rate,
        source,
        fingerprint,
    } = load_file_config(path_ref, &deserializers)?;
    let handle = register_logger_locked(config)?;

    #[cfg(feature = "yaml")]
    if let (Some(rate), Some(src)) = (refresh_rate, source)
    {
        let epoch = bump_reload_epoch();
        spawn_yaml_reloader(
            epoch,
            path_ref.to_path_buf(),
            rate,
            src,
            fingerprint,
            deserializers,
            handle,
        );
    }
    #[cfg(not(feature = "yaml"))]
    let _ = (refresh_rate, source, fingerprint, handle);

    Ok(())
}

/// 运行时无锁原子热重载 `log4rs::Config`。
///
/// # Errors
/// 当全局日志器尚未通过 `Xlog::init_*` 初始化时返回错误。
pub fn reload_config(config: Config) -> LogResult
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let handle = get_initialized_handle()?;
    let _ = bump_reload_epoch();
    handle.set_config(config);
    Ok(())
}

/// 运行时热重载 `RawConfig`（严格校验所有 appender 与 logger）。
///
/// # Errors
/// 当配置校验失败或日志器尚未初始化时返回错误（未初始化时不会打开/截断日志文件）。
#[allow(clippy::needless_pass_by_value)]
pub fn reload_raw_config(raw_config: RawConfig) -> LogResult
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let handle = get_initialized_handle()?;
    let config = build_config_from_raw(&raw_config, &Deserializers::default())?;
    let _ = bump_reload_epoch();
    handle.set_config(config);
    Ok(())
}

/// 运行时从 YAML 配置字符串无锁原子热重载日志配置。
///
/// # Errors
/// 当 YAML 解析失败、配置无效或日志器尚未初始化时返回错误。
#[cfg(feature = "yaml")]
pub fn reload_from_yaml_str(yaml_str: &str) -> LogResult
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let handle = get_initialized_handle()?;
    let raw_config = serde_yaml::from_str::<RawConfig>(yaml_str)?;
    let config = build_config_from_raw(&raw_config, &Deserializers::default())?;
    let _ = bump_reload_epoch();
    handle.set_config(config);
    Ok(())
}

/// 运行时从配置文件热重载日志配置（使用默认 `Deserializers`）。
///
/// # Errors
/// 当配置文件读取、解析、构造失败或日志器尚未初始化时返回错误。
pub fn reload_file<P>(path: P) -> LogResult
where P: AsRef<Path>
{
    reload_file_with_deserializers(path, Deserializers::default())
}

/// 运行时从配置文件热重载日志配置（允许传入自定义 `Deserializers`）。
///
/// # Errors
/// 当配置文件读取、解析、构造失败或日志器尚未初始化时返回错误（未初始化时不会打开/截断日志文件）。
pub fn reload_file_with_deserializers<P>(path: P, deserializers: Deserializers) -> LogResult
where P: AsRef<Path>
{
    let path_ref = path.as_ref();
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let handle = get_initialized_handle()?;

    let LoadedFileConfig {
        config,
        refresh_rate,
        source,
        fingerprint,
    } = load_file_config(path_ref, &deserializers)?;
    let epoch = bump_reload_epoch();
    handle.set_config(config);

    #[cfg(feature = "yaml")]
    if let (Some(rate), Some(src)) = (refresh_rate, source)
    {
        spawn_yaml_reloader(
            epoch,
            path_ref.to_path_buf(),
            rate,
            src,
            fingerprint,
            deserializers,
            handle.clone(),
        );
    }
    #[cfg(not(feature = "yaml"))]
    let _ = (refresh_rate, source, fingerprint, epoch);

    Ok(())
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[cfg(feature = "yaml")]
    #[test]
    fn init_from_yaml_str_rejects_invalid_yaml()
    {
        let err = init_from_yaml_str(":::not_valid_yaml:::\n\t[").unwrap_err();
        assert!(err.downcast_ref::<serde_yaml::Error>().is_some());
    }

    #[cfg(feature = "yaml")]
    #[test]
    fn init_from_yaml_str_rejects_unknown_appender_kind()
    {
        let bad_yaml = r#"
appenders:
  broken:
    kind: nonexistent_appender_kind
root:
  level: info
  appenders:
    - broken
"#;
        let err = init_from_yaml_str(bad_yaml).unwrap_err();
        assert!(err.to_string().contains("deserializing"));
    }

    #[test]
    fn init_file_rejects_nonexistent_path()
    {
        let err = init_file("/nonexistent/path/to/log4rs_conf.yaml").unwrap_err();
        assert_ne!(err.to_string(), "");
    }

    #[cfg(feature = "yaml")]
    #[test]
    fn reload_before_init_returns_error_without_creating_log_file()
    {
        if !is_initialized()
        {
            let probe = std::env::temp_dir().join(format!(
                "xlog_never_created_{}.log",
                std::process::id()
            ));
            let _ = fs::remove_file(&probe);
            let escaped = probe.to_string_lossy().replace('\\', "\\\\");
            let yaml = format!(
                "appenders:\n  f:\n    kind: file\n    path: \"{escaped}\"\n    append: false\nroot:\n  level: info\n  appenders:\n    - f\n"
            );
            let err = reload_from_yaml_str(&yaml).unwrap_err();
            assert!(err.to_string().contains("not been initialized"));
            assert!(!probe.exists(), "failed pre-init reload must not create or truncate log files");
        }
    }
}
