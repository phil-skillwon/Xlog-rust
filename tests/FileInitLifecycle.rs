//! 集成测试：验证 `init_file` 直接加载真实 YAML 配置文件并严格校验配置错误。

#![cfg(feature = "yaml")]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use Xlog::{INFO, INFO_ONCE};

fn unique_temp_path(name: &str) -> PathBuf
{
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "xlog_file_init_{}_{}_{}",
        std::process::id(),
        nanos,
        name
    ))
}

#[test]
fn init_file_validates_strictly_and_writes_logs()
{
    let bad_yaml_path = unique_temp_path("bad.yaml");
    fs::write(
        &bad_yaml_path,
        r#"
appenders:
  bad:
    kind: unknown_kind_xyz
root:
  level: info
  appenders:
    - bad
"#,
    )
    .unwrap();
    // 严格校验必须返回 Err（原 log4rs::init_file 会静默吞错返回 Ok）
    assert!(Xlog::init_file(&bad_yaml_path).is_err());
    assert!(!Xlog::is_initialized());

    let log_path = unique_temp_path("out.log");
    let good_yaml_path = unique_temp_path("GOOD.YAML");
    let escaped = log_path.to_string_lossy().replace('\\', "\\\\");
    fs::write(
        &good_yaml_path,
        format!(
            r#"
appenders:
  f:
    kind: file
    path: "{escaped}"
    encoder:
      pattern: "{{l}}:{{m}}{{n}}"
root:
  level: info
  appenders:
    - f
"#
        ),
    )
    .unwrap();

    Xlog::init_file(&good_yaml_path).expect("valid yaml file init succeeds");
    assert!(Xlog::is_initialized());
    INFO!("hello_from_file_init");
    for i in 0..5
    {
        INFO_ONCE!("once_msg_{i}");
    }
    Xlog::flush();

    let content = fs::read_to_string(&log_path).expect("read log file");
    assert!(content.contains("INFO:hello_from_file_init"));
    assert!(content.contains("INFO:once_msg_0"));
    assert!(!content.contains("once_msg_1"));

    // 验证带超长 refresh_rate (3600s) 的热重载线程可被后续 reload 经 Condvar 立即唤醒退出（无线程泄漏）
    let refresh_yaml_path = unique_temp_path("refresh.yaml");
    fs::write(
        &refresh_yaml_path,
        format!(
            r#"
refresh_rate: 3600 seconds
appenders:
  f:
    kind: file
    path: "{escaped}"
    append: true
    encoder:
      pattern: "{{l}}:{{m}}{{n}}"
root:
  level: warn
  appenders:
    - f
"#
        ),
    )
    .unwrap();
    Xlog::reload_file(&refresh_yaml_path).expect("reload with refresh_rate succeeds");
    assert_eq!(
        Xlog::__private::log::max_level(),
        Xlog::__private::log::LevelFilter::Warn
    );
    Xlog::reload_file(&good_yaml_path).expect("superseding reload cancels previous watcher");
    assert_eq!(
        Xlog::__private::log::max_level(),
        Xlog::__private::log::LevelFilter::Info
    );

    let _ = fs::remove_file(&bad_yaml_path);
    let _ = fs::remove_file(&good_yaml_path);
    let _ = fs::remove_file(&refresh_yaml_path);
    let _ = fs::remove_file(&log_path);
}
