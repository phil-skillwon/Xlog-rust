//! 集成测试：验证真实 `log4rs` 托管生命周期（初始化、重复初始化不污染 max_level、热重载与刷盘）。

#![cfg(feature = "yaml")]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use Xlog::{DEBUG, ERROR, INFO, WARN};

fn unique_temp_path(name: &str) -> PathBuf
{
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "xlog_lifecycle_{}_{}_{}",
        std::process::id(),
        nanos,
        name
    ))
}

fn make_file_yaml(log_path: &std::path::Path, level: &str) -> String
{
    let escaped = log_path.to_string_lossy().replace('\\', "\\\\");
    format!(
        r#"
appenders:
  file_out:
    kind: file
    path: "{escaped}"
    append: true
    encoder:
      pattern: "{{l}}|{{m}}{{n}}"
root:
  level: {level}
  appenders:
    - file_out
"#
    )
}

#[test]
fn init_duplicate_does_not_corrupt_max_level_and_reload_switches_config()
{
    let log_file = unique_temp_path("main.log");
    let yaml_file = unique_temp_path("reload.yaml");

    assert!(!Xlog::is_initialized());
    assert!(Xlog::handle().is_none());

    // 1) 首次初始化为 info 级别
    Xlog::init_from_yaml_str(&make_file_yaml(&log_file, "info")).expect("first init succeeds");
    assert!(Xlog::is_initialized());
    assert!(Xlog::handle().is_some());
    assert_eq!(
        Xlog::__private::log::max_level(),
        Xlog::__private::log::LevelFilter::Info
    );

    // 2) 重复初始化（尝试设为 error 且 append: false）必须失败，
    //    既绝不污染当前生效的 max_level (仍为 Info)，也绝不截断已有日志文件！
    DEBUG!("debug_before_reload_dropped");
    INFO!("info_before_reload_kept");
    Xlog::flush();
    let truncate_yaml = make_file_yaml(&log_file, "error").replace("append: true", "append: false");
    let dup_err = Xlog::init_from_yaml_str(&truncate_yaml).unwrap_err();
    assert!(dup_err.to_string().contains("already been initialized"));
    assert_eq!(
        Xlog::__private::log::max_level(),
        Xlog::__private::log::LevelFilter::Info
    );
    let after_dup = fs::read_to_string(&log_file).expect("read after failed duplicate init");
    assert!(
        after_dup.contains("INFO|info_before_reload_kept"),
        "failed duplicate init must not truncate existing log file"
    );

    // 3) 运行时无锁原子热重载到 error 级别
    Xlog::reload_from_yaml_str(&make_file_yaml(&log_file, "error")).expect("reload to error");
    assert_eq!(
        Xlog::__private::log::max_level(),
        Xlog::__private::log::LevelFilter::Error
    );
    WARN!("warn_dropped_at_error");
    ERROR!("error_kept_at_error");
    Xlog::flush();

    // 4) 通过 reload_file 热重载回 debug 级别
    fs::write(&yaml_file, make_file_yaml(&log_file, "debug")).expect("write reload yaml");
    Xlog::reload_file(&yaml_file).expect("reload_file to debug");
    assert_eq!(
        Xlog::__private::log::max_level(),
        Xlog::__private::log::LevelFilter::Debug
    );
    DEBUG!("debug_after_file_reload_kept");
    Xlog::flush();

    let content = fs::read_to_string(&log_file).expect("read log output");
    assert!(!content.contains("debug_before_reload_dropped"));
    assert!(content.contains("INFO|info_before_reload_kept"));
    assert!(!content.contains("warn_dropped_at_error"));
    assert!(content.contains("ERROR|error_kept_at_error"));
    assert!(content.contains("DEBUG|debug_after_file_reload_kept"));

    let _ = fs::remove_file(&log_file);
    let _ = fs::remove_file(&yaml_file);
}
