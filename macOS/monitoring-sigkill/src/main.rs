//! 在交互式终端中引导用户授权，并用系统自带的 eslogger 采集信号和退出事件。

use std::env;
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, IsTerminal};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "Usage: monitoring-sigkill [--record-only | --help]";

/// 打开完全磁盘访问权限面板。系统版本可能影响跳转位置，因此同时给出手动路径。
/// 用户可能需要退出并重新打开终端；重启后可用 --record-only 直接采集。
fn guide_authorization() -> io::Result<()> {
    eprintln!(
        "In System Settings > Privacy & Security > Full Disk Access, enable the terminal app running this command."
    );
    let status = Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
        .status();
    if !matches!(status, Ok(status) if status.success()) {
        eprintln!("Open System Settings manually to continue.");
    }
    eprintln!(
        "If macOS asks you to reopen the terminal, do so and rerun with --record-only. Otherwise, press Enter here when ready, or Ctrl-C to cancel."
    );
    // 标准输入关闭意味着用户没有确认，避免意外启动全机采集。
    if io::stdin().read_line(&mut String::new())? == 0 {
        return Err(io::Error::other("Input closed before confirmation."));
    }
    Ok(())
}

/// 先以当前用户身份独占创建日志，再让 sudo 启动 eslogger。
/// 标准错误仍连接终端，以便用户看见密码提示、权限错误和其他诊断信息。
fn record() -> io::Result<()> {
    // 以构建时 Cargo.toml 所在目录为基准，从不同工作目录启动也会写入同一处。
    let log_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("log");
    // 首次采集时创建私有目录；重复或并发启动时可以复用已有目录。
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&log_dir)
        .map_err(|error| {
            io::Error::other(format!("Cannot create {}: {error}", log_dir.display()))
        })?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis();
    let path = log_dir.join(format!(
        "es-events-{timestamp}-{}.jsonl",
        std::process::id()
    ));
    let log = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|error| io::Error::other(format!("Cannot create {}: {error}", path.display())))?;
    eprintln!(
        "Starting eslogger. Output: {}. Press Ctrl-C to stop.",
        path.display()
    );
    // 用 sudo 替换启动器，终端可直接中断采集，调用方也能收到真实退出状态。
    Err(Command::new("/usr/bin/sudo")
        .args(["/usr/bin/eslogger", "signal", "exit"])
        .stdout(log)
        .exec())
}

/// 默认引导首次授权；终端已有权限时，--record-only 跳过设置页面。
fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let record_only = match args.as_slice() {
        [] => false,
        [arg] if arg == "--record-only" => true,
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(io::Error::other(USAGE)),
    };
    if !io::stdin().is_terminal() {
        return Err(io::Error::other(
            "Run this command in an interactive macOS terminal.",
        ));
    }
    if !record_only {
        guide_authorization()?;
    }
    record()
}
