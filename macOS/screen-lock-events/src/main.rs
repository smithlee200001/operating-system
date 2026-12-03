//! 根据本机登录会话日志还原指定时间段，在原生窗口中查看时间线，也可显式导出 HTML。

mod gui;
mod history;
mod report;
mod timeline;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use std::{env, error::Error, io::Write, path::PathBuf, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Moment = DateTime<Local>;

const USAGE: &str = "Usage: screen-lock-events [START END]\n       screen-lock-events --html START END\nTimes: YYYY-MM-DD HH:MM[:SS] or RFC 3339 with offset.";

/// 两个位置参数都按本地时间解释。夏令时回拨时可以用带偏移的 RFC 3339 明确指定时刻。
fn parse_time(input: &str) -> Result<Moment> {
    if let Ok(value) = DateTime::parse_from_rfc3339(input) {
        return Ok(value.with_timezone(&Local));
    }
    let time = ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"]
        .into_iter()
        .find_map(|format| NaiveDateTime::parse_from_str(input, format).ok())
        .ok_or_else(|| format!("Invalid time: {input}. {USAGE}"))?;
    Local.from_local_datetime(&time).single().ok_or_else(|| {
        format!("Ambiguous or nonexistent local time: {input}. Use RFC 3339 with a UTC offset.")
            .into()
    })
}

/// 命令行和窗口使用同一套校验，空区间、倒序区间和未来时间均不触发日志查询。
fn parse_range(start: &str, end: &str) -> Result<(Moment, Moment)> {
    let range = (parse_time(start.trim())?, parse_time(end.trim())?);
    if range.0 >= range.1 || range.1 > Local::now() {
        return Err("Expected a nonempty interval ending at or before the current time.".into());
    }
    Ok(range)
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if matches!(args.as_slice(), [help] if help == "--help" || help == "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let (export, times) = match args.as_slice() {
        [flag, rest @ ..] if flag == "--html" => (true, rest),
        rest => (false, rest),
    };
    let (start, end) = match times {
        [] if !export => {
            // 无参数启动时选最近 24 小时，截到整秒以方便用户修改输入。
            let now = Local::now();
            let end = Local.timestamp_opt(now.timestamp(), 0).unwrap();
            (end - chrono::Duration::hours(24), end)
        }
        [start, end] => parse_range(start, end)?,
        _ => return Err(USAGE.into()),
    };
    if !export {
        return gui::open(start, end);
    }
    let events = history::read(start, end)?;
    let spans = timeline::intervals(start, end, &events);
    let html = report::render(start, end, &spans)?;

    // 同一时间范围可重新生成。先在目标目录完整写入临时文件，再原子替换，避免留下半份报告。
    let stamp = |t: Moment| t.format("%Y%m%d-%H%M%S%.f%z").to_string();
    let path = PathBuf::from(format!("screen-lock-{}_{}.html", stamp(start), stamp(end)));
    let mut file = tempfile::NamedTempFile::new_in(".")?;
    file.write_all(html.as_bytes())?;
    file.persist(&path)?;
    println!(
        "Report written to {}",
        env::current_dir()?.join(path).display()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}
