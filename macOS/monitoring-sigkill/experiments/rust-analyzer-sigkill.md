# 示例：活动监视器强制终止 rust-analyzer

2026 年 12 月 2 日，活动监视器（PID `9021`）向 `rust-analyzer`（PID `8182`，pidversion `9659011`）发送了 `SIGKILL`。约 **1.845 秒**后，系统记录到同一进程实例因 `SIGKILL` 退出。

## 事件时间线

下表行号链接到同目录示例日志中的对应记录。表中时间已从 UTC 转为北京时间（UTC+8）。[查看示例日志](./rust-analyzer-sigkill.jsonl)

| 日志行号 | 北京时间 | 事件 | 关键字段 |
| ---: | --- | --- | --- |
| [1](./rust-analyzer-sigkill.jsonl#L1) | 16:27:22.025248137 | 活动监视器向 `rust-analyzer` 发送信号 | `process.signing_id = com.apple.ActivityMonitor`，发送方 PID 为 `9021`。`event.signal.sig = 9`，目标 PID 为 `8182`，pidversion 为 `9659011`。 |
| [2](./rust-analyzer-sigkill.jsonl#L2) | 16:27:23.870675666 | `rust-analyzer` 退出 | `process.audit_token` 中的 PID 为 `8182`，pidversion 为 `9659011`。`event.exit.stat = 9`。 |
| [3](./rust-analyzer-sigkill.jsonl#L3) | 16:27:23.881581285 | `rust-analyzer-proc-macro-srv` 退出 | PID 为 `10492`，pidversion 为 `9662929`。`event.exit.stat = 0`，表示正常退出，退出码为 0。 |

## 如何从日志中读出进程名

这三条记录的进程对象都没有独立的 `name` 字段。日志保存了可执行文件的完整路径，取最后一个 `/` 之后的文件名即可识别程序。

| 日志行号 | 进程角色 | 路径字段 | 可执行文件名 |
| ---: | --- | --- | --- |
| [1](./rust-analyzer-sigkill.jsonl#L1) | 信号发送方 | `process.executable.path` | `Activity Monitor` |
| [1](./rust-analyzer-sigkill.jsonl#L1) | 信号接收方 | `event.signal.target.executable.path` | `rust-analyzer` |
| [2](./rust-analyzer-sigkill.jsonl#L2) | 因 `SIGKILL` 退出的进程 | `process.executable.path` | `rust-analyzer` |
| [3](./rust-analyzer-sigkill.jsonl#L3) | 正常退出的进程 | `process.executable.path` | `rust-analyzer-proc-macro-srv` |

## 判断依据

第 1 行记录了发送信号的应用和接收方。将该行的 `event.signal.target.audit_token` 与第 2 行的 `process.audit_token` 对照，PID 和 pidversion 均匹配，可以将两条事件归到同一个目标实例。

按 `wait(2)` 规则解码第 2 行的原始退出状态，`WIFSIGNALED(9)` 为真，`WTERMSIG(9)` 为 `9`（`SIGKILL`）。第 3 行虽然也含有 `rust-analyzer` 字样，但进程标识和退出状态均不同，应单独计为一次正常退出。
