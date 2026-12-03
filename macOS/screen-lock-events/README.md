# macOS 锁屏与非锁屏时间

回查过去的锁屏和解锁时间，可以读取 `loginwindow` 的统一日志。从现在开始记录，可以用系统自带的 `eslogger` 订阅图形会话事件。两种方式记录的都是会话状态变化。`pmset` 的睡眠和唤醒记录适合分析整机电源状态，无法单独确定会话何时解锁。

## 在原生窗口中查看时间线

从仓库根目录运行以下命令会直接打开 GPUI 窗口。它在后台读取当前用户的系统日志，默认查看最近 24 小时。首次构建需要 Rust 和包含 Metal 工具链的 Xcode。

```bash
# 打开原生窗口，默认查询最近 24 小时。
cargo run --manifest-path macOS/screen-lock-events/Cargo.toml

# 也可以指定窗口的初始时间范围。
cargo run --manifest-path macOS/screen-lock-events/Cargo.toml -- \
  '2026-12-02 00:00' '2026-12-03 15:55'
```

在窗口中修改「开始时间」和「结束时间」，点击「查看分布」或按回车。选中的时间段在缓存范围内时直接重绘；超出缓存时重新查询日志。「恢复初始范围」返回启动时的起止时间。

整段时间共用一条连续横轴。图例列出锁屏、非锁屏和未知的时长及占比，悬停色块或滚动下方明细可查看具体的起止时间。灰色表示状态未知，计入占比的分母。跨午夜的连续锁屏显示为一个色块。

常用时可运行 `cargo install --path macOS/screen-lock-events`，之后直接运行 `screen-lock-events`。命令行和窗口都支持本地时间（精确到分钟或秒）和带偏移的 RFC 3339 时间，例如 `2026-12-02T10:30:15+08:00`。遇到夏令时回拨、同一钟点出现两次时，请使用带偏移的写法。

## 导出离线 HTML

需要保留或分享报告时，在起止时间前加上 `--html`。命令会在当前目录写入 HTML 并打印路径。

```bash
# 将指定范围的时间线导出为单文件报告。
cargo run --manifest-path macOS/screen-lock-events/Cargo.toml -- \
  --html '2026-12-02 00:00' '2026-12-03 15:55'
```

打开报告后可在已导出的时间范围内筛选和恢复全部记录。

工具按运行用户的 UID（请直接运行，避免用 `sudo` 切换为 root）读取系统保留的通知，先把起点前一小时与所选时段一起查询。若未找到前序事件，再依次向前补查到起点前 5 小时、24 小时，必要时继续查剩余留存日志。工具会读取本次开机时间；查询完全落在开机首小时之后时，只查登录会话和关机通知。查询可能跨越开机边界或无法取得开机时间时，仍查内核的启动记录。终端会显示每次系统查询的范围、耗时和匹配条数。识别到会话边界或缺少起始状态时标为未知。统计依赖日志的完整性：系统若漏记某次切换且没有留下可识别的断点，仅靠现存通知无法发现这段缺口。

## 回查历史事件

在终端执行以下命令，查询最近 48 小时的锁屏和解锁通知。一次状态变化可能产生多条日志，这里只取 `sendBSDNotification`，避免重复计数。

```bash
# 仅匹配 loginwindow 发出的两种屏幕状态通知，保留每条通知的原始时间戳。
/usr/bin/log show --last 48h --info --style compact \
  --predicate 'process == "loginwindow" AND (
    eventMessage CONTAINS "sendBSDNotification: com.apple.sessionagent.screenIsLocked," OR
    eventMessage CONTAINS "sendBSDNotification: com.apple.sessionagent.screenIsUnlocked,"
  )'
```

每行开头是事件时间。`screenIsLocked` 表示锁屏，`screenIsUnlocked` 表示解锁。行末的 `with object:501` 是本机输出中的一个用户 ID；可用 `id -u` 查看当前用户 ID。同一用户可能先后建立多个登录会话，配对时要留意注销和重启。

如果要查某个自然日，把 `--last 48h` 换成起止时间，例如 `--start '2026-12-02 00:00:00' --end '2026-12-03 00:00:00'`。如果当天第一条是解锁，向前多查一段，找到前一次锁屏，再把区间裁到当天零点。统一日志的保留时间和消息文本会随系统环境变化；空结果也可能是所需记录已不可用。

## 从现在开始记录

在“系统设置 → 隐私与安全性 → 完全磁盘访问权限”中，给运行命令的终端应用开启权限。若系统提示重开终端，重开后再执行：

```bash
# 订阅锁屏、解锁和注销事件；每行一个 JSON 对象，追加到当前用户主目录下的文件。
sudo /usr/bin/eslogger lw_session_lock lw_session_unlock lw_session_logout \
  >> ~/screen-lock-events.jsonl
```

保持命令运行，按 `Control + Command + Q` 锁屏，随后正常解锁。回到终端按 `Ctrl-C` 停止采集，用 `tail -n 2 ~/screen-lock-events.jsonl` 查看最近两条事件。采集从订阅成功时开始，中断期间的事件需要另查历史日志。

读取 JSON 时，取顶层的事件时间 `time`，再看 `event` 中的事件类型。锁屏和解锁事件都带有 `username` 和 `graphical_session_id`，可按图形会话分别计算。[Apple 锁屏事件文档](https://developer.apple.com/documentation/endpointsecurity/es_event_lw_session_lock_t) · [Apple 解锁事件文档](https://developer.apple.com/documentation/endpointsecurity/es_event_lw_session_unlock_t)

## 计算锁屏与非锁屏时长

| 同一会话中先后发生的事件 | 如何统计 |
| --- | --- |
| 锁屏 → 解锁 | 两个时间戳之差是锁屏时长，包含期间的整机睡眠。 |
| 解锁 → 锁屏 | 两个时间戳之差是非锁屏时长。会话解锁期间，用户也可能已离开。 |
| 锁屏或解锁 → 注销 | 该会话在注销时结束；如果统计会话内的状态时长，可在注销时截断。 |
| 采集中断或重启 | 保留已确认的区间，把无法确认的时段标为未知，避免跨缺口配对。 |

例如，假设当天 `23:50:00.250` 锁屏，次日 `00:10:01.500` 解锁，锁屏持续 **20 分 1.250 秒**。时间线上显示一个连续区间。按自然日汇总时，在本地午夜拆分，各自计入当天。
