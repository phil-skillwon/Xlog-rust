//! `log4rs` 日志初始化封装模块。

use std::error::Error as StdError;
use std::path::Path;

/// 重导出 `log4rs` 配置结构体与反序列化器。
pub use log4rs::config::{Deserializers, RawConfig};

/// 通用线程安全初始化结果类型（与标准库 `?` 及任意自定义错误链天然兼容）。
pub type LogResult<T = ()> = std::result::Result<T, Box<dyn StdError + Send + Sync + 'static>>;

/// 封装 `log4rs::init_raw_config`。
///
/// # Errors
/// 当 `raw_config` 无法构造成有效 `log4rs` 日志器或全局日志器已被初始化时返回错误。
pub fn init_raw_config(raw_config: RawConfig) -> LogResult
{
    log4rs::init_raw_config(raw_config)?;
    Ok(())
}

/// 从 YAML 配置字符串一步反序列化并初始化 `log4rs`（内部委托 [`init_raw_config`]）。
///
/// # Errors
/// 当 YAML 文本解析失败或 `log4rs` 初始化失败时返回错误。
#[cfg(feature = "yaml")]
pub fn init_from_yaml_str(yaml_str: &str) -> LogResult
{
    let raw_config = serde_yaml::from_str::<RawConfig>(yaml_str)?;
    init_raw_config(raw_config)
}

/// 封装 `log4rs::init_file`（使用默认 `Deserializers`）。
///
/// # Errors
/// 当配置文件读取、解析或 `log4rs` 初始化失败时返回错误。
pub fn init_file<P>(path: P) -> LogResult
where P: AsRef<Path>
{
    init_file_with_deserializers(path, Deserializers::default())
}

/// 封装 `log4rs::init_file`（允许传入自定义 `Deserializers`）。
///
/// # Errors
/// 当配置文件读取、解析或 `log4rs` 初始化失败时返回错误。
pub fn init_file_with_deserializers<P>(path: P, deserializers: Deserializers) -> LogResult
where P: AsRef<Path>
{
    log4rs::init_file(path.as_ref(), deserializers)?;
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

    #[test]
    fn init_file_rejects_nonexistent_path()
    {
        let err = init_file("/nonexistent/path/to/log4rs_conf.yaml").unwrap_err();
        assert_ne!(err.to_string(), "");
    }
}
