use crate::timeline::{Span, State};
use crate::{Moment, Result};
use chrono::{Duration, Local, NaiveDate, TimeZone};
use serde_json::{Value, json};

/// 跨日按当地日历划分。少数时区会跳过午夜乃至一整天，此时取下一个存在的本地时刻。
fn day_start(mut date: NaiveDate) -> Result<Moment> {
    loop {
        for minute in 0..1440 {
            let local = date.and_hms_opt(minute / 60, minute % 60, 0).unwrap();
            if let Some(time) = Local.from_local_datetime(&local).earliest() {
                return Ok(time);
            }
        }
        date = date
            .succ_opt()
            .ok_or("Date exceeds the supported calendar range.")?;
    }
}

/// 浏览器用 BigInt 计算时长，时间戳以十进制字符串写入 JSON，保留亚毫秒精度。
fn instant(time: Moment) -> String {
    (i128::from(time.timestamp()) * 1_000_000_000 + i128::from(time.timestamp_subsec_nanos()))
        .to_string()
}

/// 导出查询机器的日界和 UTC 偏移：在其他时区打开报告，也按查询时的本地日历读图。
/// 每个本地自然日最多跨一次时区转换；若两端偏移不同，二分定位转换的整秒边界。
fn calendar(start: Moment, end: Moment) -> Result<Vec<Value>> {
    let mut periods = Vec::new();
    let mut cursor = start;
    while cursor < end {
        let day = cursor.date_naive();
        let next = day_start(day.succ_opt().ok_or("Cannot advance the calendar.")?)?.min(end);
        let offset = cursor.offset().local_minus_utc();
        let last = next - Duration::nanoseconds(1);
        let mut until = next;
        if cursor.offset() != last.offset() {
            let (mut left, mut right) = (cursor.timestamp(), last.timestamp());
            while right - left > 1 {
                let mid = left + (right - left) / 2;
                if Local.timestamp_opt(mid, 0).unwrap().offset() == cursor.offset() {
                    left = mid;
                } else {
                    right = mid;
                }
            }
            until = Local.timestamp_opt(right, 0).unwrap();
        }
        periods.push(json!([
            instant(cursor),
            instant(until),
            day.to_string(),
            offset
        ]));
        cursor = until;
    }
    Ok(periods)
}

/// 报告嵌入每个状态区间及其准确边界。浏览器裁剪这些区间即可更新图表，无需访问日志。
pub fn render(start: Moment, end: Moment, spans: &[Span]) -> Result<String> {
    let ranges: Vec<_> = spans
        .iter()
        .map(|s| {
            let state = match s.state {
                State::Locked => "locked",
                State::Unlocked => "unlocked",
                State::Unknown => "unknown",
            };
            json!([instant(s.start), instant(s.end), state])
        })
        .collect();
    let data = json!({ "periods": calendar(start, end)?, "spans": ranges, "endOffset": end.offset().local_minus_utc() });
    let format = "%Y-%m-%d %H:%M:%S%.f %:z";
    let range = format!("{} 至 {}", start.format(format), end.format(format));
    Ok(include_str!("report.html")
        .replace("{{range}}", &range)
        .replace("{{data}}", &data.to_string())
        .replace("/* REPORT_SCRIPT */", include_str!("report.js")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_clipped_days_and_precise_event_times() {
        let start = crate::parse_time("2026-12-02 23:59:59").unwrap();
        let midnight = start + Duration::seconds(1);
        let end = midnight + Duration::nanoseconds(123_456_789);
        let spans = [Span {
            start,
            end,
            state: State::Unknown,
        }];
        let periods = calendar(start, end).unwrap();
        assert_eq!(periods.len(), 2);
        assert_eq!(periods[0][1], instant(midnight));
        assert_eq!(periods[1][0], instant(midnight));
        assert_eq!(periods[1][1], instant(end));
        let html = render(start, end, &spans).unwrap();
        assert!(html.contains(&json!([instant(start), instant(end), "unknown"]).to_string()));
        assert!(!html.contains("{{data}}"));
    }
}
