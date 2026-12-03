use crate::Moment;

/// 未知用于缺少前序事件、会话结束或日志出现可识别断点的时段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Locked,
    Unlocked,
    Unknown,
}

pub struct Event {
    pub time: Moment,
    pub state: State,
    pub boot: String,
    /// 锁屏、解锁和会话通知来自 loginwindow；系统级边界没有对应的登录进程。
    pub login_pid: Option<u64>,
}

#[derive(Debug)]
pub struct Span {
    pub start: Moment,
    pub end: Moment,
    pub state: State,
}

/// 以左闭右开区间裁剪已排序的事件。重复状态只延长原区间，不增加锁屏次数。
pub fn intervals(start: Moment, end: Moment, events: &[Event]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut push = |left: Moment, right: Moment, state: State| {
        let (left, right) = (left.max(start), right.min(end));
        if left >= right {
            return;
        }
        if let Some(last) = spans.last_mut()
            && last.state == state
            && last.end == left
        {
            last.end = right;
        } else {
            spans.push(Span {
                start: left,
                end: right,
                state,
            });
        }
    };
    let mut previous: Option<&Event> = None;
    for event in events {
        let state = previous.map_or(State::Unknown, |prev| {
            // 相邻事件跨启动周期或 loginwindow 实例时，无法定位旧会话的精确结束点。
            if prev.boot != event.boot
                || matches!((prev.login_pid, event.login_pid), (Some(a), Some(b)) if a != b)
            {
                State::Unknown
            } else {
                prev.state
            }
        });
        push(previous.map_or(start, |e| e.time), event.time, state);
        previous = Some(event);
    }
    push(
        previous.map_or(start, |e| e.time),
        end,
        previous.map_or(State::Unknown, |e| e.state),
    );
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    /// 以固定起点前后的秒数构造事件，便于核对裁剪后的每个状态及其精确边界。
    fn check(input: &[(i64, State, &str, u64)], expected: &[(i64, i64, State)]) {
        let start = crate::parse_time("2026-12-02T00:00:00+08:00").unwrap();
        let at = |s| start + Duration::seconds(s);
        let events = input
            .iter()
            .map(|&(s, state, boot, pid)| Event {
                time: at(s),
                state,
                boot: boot.into(),
                login_pid: Some(pid),
            })
            .collect::<Vec<_>>();
        let result: Vec<_> = intervals(start, at(60), &events)
            .into_iter()
            .map(|s| {
                (
                    (s.start - start).num_seconds(),
                    (s.end - start).num_seconds(),
                    s.state,
                )
            })
            .collect();
        assert_eq!(result, expected);
    }

    #[test]
    fn clips_seed_and_merges_repeated_notifications() {
        use State::*;
        check(
            &[
                (-40, Locked, "a", 1),
                (10, Locked, "a", 1),
                (20, Unlocked, "a", 1),
                (60, Locked, "a", 1),
            ],
            &[(0, 20, Locked), (20, 60, Unlocked)],
        );
    }

    #[test]
    fn unknown_until_first_record_and_after_logout() {
        use State::*;
        check(&[], &[(0, 60, Unknown)]);
        check(
            &[(10, Unlocked, "a", 1), (40, Unknown, "a", 1)],
            &[(0, 10, Unknown), (10, 40, Unlocked), (40, 60, Unknown)],
        );
    }

    #[test]
    fn changed_boot_or_login_process_breaks_continuity() {
        use State::*;
        for (boot, pid) in [("b", 1), ("a", 2)] {
            check(
                &[(-20, Locked, "a", 1), (30, Unlocked, boot, pid)],
                &[(0, 30, Unknown), (30, 60, Unlocked)],
            );
        }
    }
}
