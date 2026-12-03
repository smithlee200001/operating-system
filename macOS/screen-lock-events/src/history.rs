use crate::timeline::{Event, State};
use crate::{Moment, Result};
use chrono::{DateTime, Duration, Local, TimeZone};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

/// 收窄系统查询范围，避免导出其他用户的活动。消息的 object/userID 是会话用户；
/// JSON 顶层的 userID 属于发出日志的进程，loginwindow 在本机以 root 身份发出通知。
fn predicate(uid: u32, include_boot: bool) -> String {
    let session = format!(
        r#"(process == "loginwindow" AND
        (eventMessage ENDSWITH ", with object:{uid}" OR eventMessage ENDSWITH ", with userID:{uid}") AND
        (eventMessage CONTAINS "sendBSDNotification: com.apple.sessionagent.screenIsLocked," OR
         eventMessage CONTAINS "sendBSDNotification: com.apple.sessionagent.screenIsUnlocked," OR
         eventMessage CONTAINS "com.apple.userWillLogOut," OR
         eventMessage CONTAINS "com.apple.logoutInitiated," OR
         eventMessage CONTAINS "com.apple.system.loginwindow.logoutInitiated," OR
         eventMessage CONTAINS "com.apple.sessionDidLogin,")) OR
        (process == "reboot" AND eventMessage CONTAINS "SHUTDOWN_TIME")"#
    );
    if include_boot {
        format!(
            r#"{session} OR (process == "kernel" AND eventMessage BEGINSWITH "Darwin Kernel Version")"#
        )
    } else {
        session
    }
}

/// kern.boottime 是本机当前启动周期的起点。无法取得时，保留原有内核边界查询。
fn boot_time() -> Option<Moment> {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", "kern.boottime"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let (_, after) = text.split_once("sec = ")?;
    let seconds = after.split_once(',')?.0.trim().parse().ok()?;
    Local.timestamp_opt(seconds, 0).single()
}

/// 查询完全处于本次启动后时无需搜索旧的内核启动横幅。保留开机首小时的完整扫描，
/// 以覆盖启动消息异步落盘；向前补查的每个窗口都独立判定，跨启动和无下界查询始终查内核。
fn needs_boot_events(from: Option<Moment>, boot: Option<Moment>) -> bool {
    !matches!((from,boot), (Some(from),Some(boot)) if from.signed_duration_since(boot) >= Duration::hours(1))
}

/// 对每个匹配对象严格检查时间和启动标识。损坏或不兼容的日志不能被静默当作无事件。
fn event(row: &Value) -> Result<Event> {
    let field = |name: &str| {
        row[name]
            .as_str()
            .ok_or_else(|| format!("Missing log field: {name}"))
    };
    let message = field("eventMessage")?;
    let state = if message.contains("sendBSDNotification: com.apple.sessionagent.screenIsLocked,") {
        State::Locked
    } else if message.contains("sendBSDNotification: com.apple.sessionagent.screenIsUnlocked,") {
        State::Unlocked
    } else {
        State::Unknown
    };
    let time = DateTime::parse_from_str(field("timestamp")?, "%Y-%m-%d %H:%M:%S%.f%z")?;
    let login_pid = if field("processImagePath")?.ends_with("/loginwindow") {
        Some(
            row["processID"]
                .as_u64()
                .ok_or("Missing loginwindow process ID.")?,
        )
    } else {
        None
    };
    Ok(Event {
        time: time.with_timezone(&Local),
        state,
        boot: field("bootUUID")?.to_owned(),
        login_pid,
    })
}

/// log 的查询参数精确到秒，结束参数向上多取一秒，再按原始时间戳精确裁剪。
/// NDJSON 最后一行是 finished 记录；子进程失败或输出截断时整次查询失败。
fn query(
    filter: &str,
    from: Option<Moment>,
    until: Moment,
    mut keep: impl FnMut(Event),
) -> Result<()> {
    let began = Instant::now();
    let mut count = 0;
    let mut cmd = Command::new("/usr/bin/log");
    cmd.args(["show", "--info", "--style", "ndjson", "--predicate", filter]);
    let format = "%Y-%m-%d %H:%M:%S%z";
    if let Some(from) = from {
        cmd.arg("--start").arg(from.format(format).to_string());
    }
    cmd.arg("--end")
        .arg((until + Duration::seconds(1)).format(format).to_string());
    let mut child = cmd.stdout(Stdio::piped()).spawn()?;
    let output = child.stdout.take().ok_or("Unable to read log output.")?;
    let parsed = (|| -> Result<()> {
        let mut finished = false;
        for line in BufReader::new(output).lines() {
            let row: Value = serde_json::from_str(&line?)?;
            if row.get("finished").is_some() {
                finished = true;
                continue;
            }
            let record = event(&row)?;
            if record.time <= until && from.is_none_or(|start| record.time >= start) {
                count += 1;
                keep(record);
            }
        }
        if !finished {
            return Err("Incomplete unified log output.".into());
        }
        Ok(())
    })();
    let status = child.wait()?;
    if !status.success() {
        return Err(
            format!("Unified log query failed ({status}). Check the diagnostic above.").into(),
        );
    }
    parsed?;
    eprintln!(
        "Unified log query [{} to {}]: {} matching events in {:.2}s.",
        from.map(|time| time.to_rfc3339())
            .unwrap_or_else(|| "oldest".into()),
        until.to_rfc3339(),
        count,
        began.elapsed().as_secs_f64()
    );
    Ok(())
}

/// 只保留起点之前最新的一条事件。会话边界也参与比较，不能越过注销去找更早的锁屏。
fn remember(seed: &mut Option<Event>, event: Event) {
    if seed.as_ref().is_none_or(|prev| prev.time <= event.time) {
        *seed = Some(event);
    }
}

/// 常见查询与起点前一小时一次读出。若没有初始状态，依次扩大到起点前 5 小时、
/// 24 小时，最后才读更早的留存历史。每次只补左侧缺口，找到前序事件便停止。
fn read_with(
    start: Moment,
    end: Moment,
    mut scan: impl FnMut(Option<Moment>, Moment, &mut dyn FnMut(Event)) -> Result<()>,
) -> Result<Vec<Event>> {
    let mut left = start - Duration::hours(1);
    let mut seed = None;
    let mut events = Vec::new();
    scan(Some(left), end, &mut |event| {
        if event.time <= start {
            remember(&mut seed, event);
        } else {
            events.push(event);
        }
    })?;
    for older in [
        Some(start - Duration::hours(5)),
        Some(start - Duration::days(1)),
        None,
    ] {
        if seed.is_some() {
            break;
        }
        // 系统查询含结束时刻；边界本身已在右侧窗口检查过。
        scan(older, left, &mut |event| {
            if event.time < left {
                remember(&mut seed, event);
            }
        })?;
        if let Some(next) = older {
            left = next;
        }
    }
    events.extend(seed);
    events.sort_by_key(|event| event.time);
    Ok(events)
}

pub fn read(start: Moment, end: Moment) -> Result<Vec<Event>> {
    let id = Command::new("/usr/bin/id").arg("-u").output()?;
    if !id.status.success() {
        return Err("Unable to determine the current user ID.".into());
    }
    let uid = std::str::from_utf8(&id.stdout)?.trim().parse()?;
    let boot = boot_time();
    eprintln!("Reading screen lock events from the macOS unified log...");
    read_with(start, end, |from, until, keep| {
        let filter = predicate(uid, needs_boot_events(from, boot));
        query(&filter, from, until, keep)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_omit_kernel_for_ranges_wholly_after_startup() {
        let boot = crate::parse_time("2026-12-02T10:00:00+08:00").unwrap();
        for from in [
            None,
            Some(boot - Duration::days(1)),
            Some(boot + Duration::seconds(10)),
        ] {
            assert!(needs_boot_events(from, Some(boot)));
        }
        let later = Some(boot + Duration::days(1));
        assert!(needs_boot_events(later, None));
        assert!(!needs_boot_events(later, Some(boot)));
        for full in [false, true] {
            let filter = predicate(501, full);
            assert!(
                filter.contains("SHUTDOWN_TIME") && filter.contains("com.apple.userWillLogOut,")
            );
            assert_eq!(filter.contains("Darwin Kernel Version"), full);
        }
    }

    /// 用相对起点的秒数模拟已留存日志，同时记录查询窗口，验证查询次数及边界语义。
    fn scan_fixture(offsets: &[i64]) -> (Vec<Option<i64>>, Vec<i64>) {
        let start = crate::parse_time("2026-12-02T00:00:00+08:00").unwrap();
        let mut windows = Vec::new();
        let mut previous_left = None;
        let events = read_with(start, start + Duration::hours(1), |from, until, keep| {
            if let Some(left) = previous_left {
                assert_eq!(until, left);
            }
            windows.push(from.map(|t| (t - start).num_hours()));
            previous_left = from;
            for offset in offsets {
                let time = start + Duration::seconds(*offset);
                if time <= until && from.is_none_or(|left| time >= left) {
                    keep(Event {
                        time,
                        boot: "boot".into(),
                        login_pid: Some(1),
                        state: State::Unknown,
                    });
                }
            }
            Ok(())
        })
        .unwrap();
        (
            windows,
            events
                .iter()
                .map(|e| (e.time - start).num_seconds())
                .collect(),
        )
    }

    #[test]
    fn recent_seed_requires_one_scan_even_at_boundary() {
        assert_eq!(
            scan_fixture(&[-3600, 10]),
            (vec![Some(-1)], vec![-3600, 10])
        );
        assert_eq!(
            scan_fixture(&[-99999, 0, 10]),
            (vec![Some(-1)], vec![0, 10])
        );
    }

    #[test]
    fn crosses_midnight_and_stops_after_finding_latest_seed() {
        assert_eq!(
            scan_fixture(&[-15_000, -8_000, 20]),
            (vec![Some(-1), Some(-5)], vec![-8_000, 20])
        );
    }

    #[test]
    fn old_or_missing_seed_searches_remaining_history_once() {
        let all = vec![Some(-1), Some(-5), Some(-24), None];
        assert_eq!(
            scan_fixture(&[-110_000, 20]),
            (all.clone(), vec![-110_000, 20])
        );
        assert_eq!(scan_fixture(&[20]), (all, vec![20]));
    }
}
