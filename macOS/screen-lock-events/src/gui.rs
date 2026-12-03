//! GPUI 原生时间线。后台读取统一日志；窗口内缩小时间范围时直接裁剪缓存的状态区间。

use crate::timeline::{Span, State};
use crate::{Moment, Result, history, parse_range, timeline};
use chrono::Duration;
use gpui_kit::component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
};
use gpui_kit::*;
use std::{cell::RefCell, rc::Rc};

/// 打开系统标题栏窗口。将打开失败的错误交还命令行，使启动失败返回非零退出码。
pub fn open(start: Moment, end: Moment) -> Result<()> {
    let failure = Rc::new(RefCell::new(None));
    let outcome = failure.clone();
    application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1000.), px(660.)),
                cx,
            ))),
            window_min_size: Some(size(px(760.), px(460.))),
            ..Default::default()
        };
        if let Err(error) = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("锁屏时间线");
            cx.new(|cx| {
                let mut view = Viewer::new((start, end), window, cx);
                view.show((start, end), cx);
                view
            })
        }) {
            *outcome.borrow_mut() = Some(format!("Cannot open timeline window: {error}"));
            cx.quit();
        } else {
            cx.activate(true);
        }
    });
    match failure.take() {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}

type Range = (Moment, Moment);

/// 已查询范围完整覆盖请求时，保留相交部分的真实时长。半开区间相接不产生零宽色块。
fn clip(spans: &[Span], (start, end): Range) -> Vec<Span> {
    spans
        .iter()
        .filter(|s| s.end > start && s.start < end)
        .map(|s| Span {
            start: s.start.max(start),
            end: s.end.min(end),
            state: s.state,
        })
        .collect()
}

/// 恢复输入框时保留原时刻的偏移和全部有效小数，回拨日也能再次精确查询。
fn input_time(time: Moment) -> String {
    time.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, false)
}

fn duration(value: Duration) -> String {
    let seconds = (value + Duration::milliseconds(500)).num_seconds();
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn category(state: State) -> (&'static str, Rgba) {
    match state {
        State::Locked => ("锁屏", rgb(0x4669a1)),
        State::Unlocked => ("非锁屏", rgb(0xe2ad57)),
        State::Unknown => ("未知", rgb(0x9097a3)),
    }
}

struct Viewer {
    fields: [Entity<InputState>; 2],
    initial: Range,
    cache: Vec<Span>,
    visible: Vec<Span>,
    loading: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Viewer {
    fn new(initial: Range, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = [initial.0, initial.1]
            .map(|time| cx.new(|cx| InputState::new(window, cx).default_value(input_time(time))));
        let subscriptions = fields
            .iter()
            .map(|field| {
                cx.subscribe_in(field, window, |this, _, event, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.apply(cx);
                    }
                })
            })
            .collect();
        Self {
            fields,
            initial,
            cache: vec![],
            visible: vec![],
            loading: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        match parse_range(
            &self.fields[0].read(cx).value(),
            &self.fields[1].read(cx).value(),
        ) {
            Ok(range) => self.show(range, cx),
            Err(_) => {
                self.error = Some("请输入有效的起止时间，结束须晚于开始且不能在未来。重复的本地钟点请使用带 UTC 偏移的 RFC 3339 时间。".into());
                cx.notify();
            }
        }
    }

    /// 同时只允许一项系统查询，防止较慢的旧结果覆盖当前视图。日志错误可在窗口内重试。
    fn show(&mut self, range: Range, cx: &mut Context<Self>) {
        self.error = None;
        if let (Some(first), Some(last)) = (self.cache.first(), self.cache.last())
            && range.0 >= first.start
            && range.1 <= last.end
        {
            self.visible = clip(&self.cache, range);
        } else {
            self.loading = true;
            self.visible.clear();
            let task = cx.background_executor().spawn(async move {
                history::read(range.0, range.1)
                    .map(|events| timeline::intervals(range.0, range.1, &events))
                    .map_err(|e| e.to_string())
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.loading = false;
                    match result {
                        Ok(spans) => {
                            this.cache = spans;
                            this.visible = clip(&this.cache, range);
                            eprintln!("Loaded {} timeline intervals.", this.visible.len());
                        }
                        Err(error) => this.error = Some(format!("读取日志失败：{error}")),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// 色块位置与宽度都使用实际经过时间；跨午夜和跨时区偏移的状态各自保持连续。
    fn chart(&self, range: Range) -> Div {
        let length = (range.1 - range.0).as_seconds_f64();
        let mut track = div()
            .relative()
            .w_full()
            .h(px(42.))
            .rounded_md()
            .overflow_hidden();
        for (i, span) in self.visible.iter().enumerate() {
            let (label, color) = category(span.state);
            let x = (span.start - range.0).as_seconds_f64() / length;
            let width = (span.end - span.start).as_seconds_f64() / length;
            let tip = format!(
                "{}  {} → {}  ·  {}",
                label,
                span.start.format("%m-%d %T%.3f %:z"),
                span.end.format("%m-%d %T%.3f %:z"),
                duration(span.end - span.start)
            );
            track = track.child(
                div()
                    .id(("span", i))
                    .absolute()
                    .left(relative(x as f32))
                    .w(relative(width as f32))
                    .h_full()
                    .bg(color)
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)),
            );
        }
        let legend = [State::Locked, State::Unlocked, State::Unknown].map(|state| {
            let sum: Duration = self
                .visible
                .iter()
                .filter(|s| s.state == state)
                .map(|s| s.end - s.start)
                .sum();
            let (name, color) = category(state);
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(div().size_3().rounded_sm().bg(color))
                .child(format!(
                    "{name}  {}  ({:.2}%)",
                    duration(sum),
                    100. * sum.as_seconds_f64() / length
                ))
        });
        let stamp = |t: Moment| t.format("%Y-%m-%d %H:%M:%S%.f %:z").to_string();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().gap_5().children(legend))
            .child(track)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_sm()
                    .child(stamp(range.0))
                    .child(stamp(range.1)),
            )
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fields = self
            .fields
            .iter()
            .zip(["开始时间", "结束时间"])
            .map(|(field, label)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().child(label))
                    .child(Input::new(field))
            });
        let mut page = div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .p_6()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("锁屏时间线"),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .children(fields)
                    .child(
                        Button::new("apply")
                            .primary()
                            .label("查看分布")
                            .disabled(self.loading)
                            .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                    )
                    .child(
                        Button::new("restore")
                            .label("恢复初始范围")
                            .disabled(self.loading)
                            .on_click(cx.listener(|this, _, window, cx| {
                                for (field, time) in
                                    this.fields.iter().zip([this.initial.0, this.initial.1])
                                {
                                    field.update(cx, |s, cx| {
                                        s.set_value(input_time(time), window, cx)
                                    });
                                }
                                this.show(this.initial, cx);
                            })),
                    ),
            );
        if let Some(message) = &self.error {
            page = page.child(div().text_color(cx.theme().danger).child(message.clone()));
        }
        if self.loading {
            return page.child("正在读取 macOS 统一日志…");
        }
        if let (Some(first), Some(last)) = (self.visible.first(), self.visible.last()) {
            page =
                page.child(self.chart((first.start, last.end)))
                    .child(
                        div()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .pb_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("区间明细（{}）", self.visible.len())),
                    )
                    .child(
                        uniform_list(
                            "intervals",
                            self.visible.len(),
                            cx.processor(|this, items: std::ops::Range<usize>, _, _| {
                                this.visible[items]
                                    .iter()
                                    .map(|s| {
                                        let (label, color) = category(s.state);
                                        div()
                                            .flex()
                                            .gap_3()
                                            .items_center()
                                            .h(px(34.))
                                            .text_sm()
                                            .child(div().size_2().rounded_full().bg(color))
                                            .child(div().w(px(55.)).child(label))
                                            .child(div().flex_1().child(
                                                s.start.format("%Y-%m-%d %T%.3f %:z").to_string(),
                                            ))
                                            .child("→")
                                            .child(div().flex_1().child(
                                                s.end.format("%Y-%m-%d %T%.3f %:z").to_string(),
                                            ))
                                            .child(duration(s.end - s.start))
                                    })
                                    .collect()
                            }),
                        )
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    );
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Span, State, clip};

    #[test]
    fn overnight_filter_preserves_one_span_and_excludes_touching_endpoints() {
        let start = crate::parse_time("2026-12-02 23:50").unwrap();
        let end = start + Duration::minutes(20);
        let spans = [
            Span {
                start: start - Duration::hours(1),
                end: start,
                state: State::Unlocked,
            },
            Span {
                start,
                end: end + Duration::hours(1),
                state: State::Locked,
            },
        ];
        let clipped = clip(&spans, (start, end));
        assert_eq!(clipped.len(), 1);
        assert_eq!(
            (clipped[0].start, clipped[0].end, clipped[0].state),
            (start, end, State::Locked)
        );
    }

    /// 使用 GPUI 测试窗口点击真实按钮，校验筛选、无效输入和恢复初始范围的完整交互。
    #[gpui_kit::test]
    fn filter_and_restore_in_native_window(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};
        let start = crate::parse_time("2026-12-02 23:00").unwrap();
        let end = start + Duration::hours(2);
        let (window_handle, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let mut view = super::Viewer::new((start, end), window, cx);
                    view.cache = vec![Span {
                        start,
                        end,
                        state: State::Locked,
                    }];
                    view.show((start, end), cx);
                    view
                })
            })
            .unwrap()
        });
        cx.update_window(window_handle, |_, window, cx| {
            let fields = view.read(cx).fields.clone();
            let left = start + Duration::minutes(50);
            let right = end - Duration::minutes(50);
            fields[0].update(cx, |s, cx| s.set_value(super::input_time(left), window, cx));
            fields[1].update(cx, |s, cx| {
                s.set_value(super::input_time(right), window, cx)
            });
            window.render_frame(cx);
            window.click("apply", cx);
            let spans = &view.read(cx).visible;
            assert_eq!(spans.len(), 1);
            assert_eq!((spans[0].start, spans[0].end), (left, right));
            fields[1].update(cx, |s, cx| s.set_value("invalid", window, cx));
            window.click("apply", cx);
            assert!(view.read(cx).error.is_some());
            window.click("restore", cx);
            assert!(view.read(cx).error.is_none());
            assert_eq!(
                (view.read(cx).visible[0].start, view.read(cx).visible[0].end),
                (start, end)
            );
        })
        .unwrap();
    }
}
