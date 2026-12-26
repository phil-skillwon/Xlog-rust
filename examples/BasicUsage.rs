//! 演示 `Xlog-rust`（`Xlog`）初始化、刷盘与 ROS2 风格限频日志宏的基本用法。

use std::thread;
use std::time::Duration;

use Xlog::{
    DEBUG_SKIPFIRST_THROTTLE, ERROR_THROTTLE, INFO, INFO_ONCE, WARN_SKIPFIRST,
};

const DEMO_LOG_YAML: &str = r#"
appenders:
  stdout:
    kind: console
    encoder:
      pattern: "{d(%Y-%m-%d %H:%M:%S.%3f %Z)} - {h({l})} - {m}{n}"
root:
  level: trace
  appenders:
    - stdout
"#;

fn main() -> Xlog::LogResult
{
    Xlog::init_from_yaml_str(DEMO_LOG_YAML)?;
    INFO!("Xlog initialized");

    for iter in 0..8
    {
        INFO_ONCE!("INFO_ONCE 仅首次输出: iter={iter}");
        WARN_SKIPFIRST!("WARN_SKIPFIRST 跳过首次输出: iter={iter}");
        ERROR_THROTTLE!(100, "ERROR_THROTTLE 每 100ms 最多输出 1 次: iter={iter}");
        DEBUG_SKIPFIRST_THROTTLE!(100, "DEBUG_SKIPFIRST_THROTTLE 跳过首次后每 100ms 输出: iter={iter}");
        thread::sleep(Duration::from_millis(35));
    }

    // 可选：内置 console/file/rolling_file 自动刷盘；接入自定义缓冲/异步 appender 时建议退出前调用。
    Xlog::flush();
    Ok(())
}
