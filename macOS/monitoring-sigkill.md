# 在 macOS 上追查进程被强制终止的原因

要查明哪个进程向目标发送了 `SIGKILL`（信号 9），以及目标是否因此退出，应在问题发生前让独立观察进程订阅 Endpoint Security 的 `signal` 和 `exit` 事件。目标进程无法捕获 `SIGKILL`，因此无法在收到该信号时自行记录退出原因。

## 采集事件

临时排查时，给运行命令的终端开启“完全磁盘访问权限”，然后在复现问题前启动系统自带的 `eslogger`。

```bash
(
  # 限制新建日志文件的访问权限，仅允许当前用户读写。
  umask 077
  sudo /usr/bin/eslogger signal exit > "$HOME/es-events-$(date +%Y%m%d-%H%M%S).jsonl"
)
```

复现后按 `Ctrl-C` 停止采集。日志保存在当前用户的主目录，包含采集期间系统范围内观察到的信号和退出事件。

## 关联发送方、目标和退出结果

1. **定位发送方和目标。** 找到 `event.signal.sig == 9` 的 `signal` 事件。顶层 `process` 是发送方，可用 `process.signing_id` 和 `process.executable.path` 识别程序，用 `process.audit_token` 标识进程实例。`event.signal.target` 是接收方。[Apple 信号事件说明](https://developer.apple.com/documentation/endpointsecurity/es_event_signal_t)
2. **匹配进程实例。** 从 `event.signal.target.audit_token` 取出 `pid` 和 `pidversion`，在随后的 `exit` 事件中找到 `process.audit_token` 两项均匹配的记录。PID 可能被复用，匹配版本号可以避免将另一实例的退出归到当前目标。
3. **确认退出原因。** 按 `wait(2)` 规则解码 `event.exit.stat`。先用 `WIFSIGNALED(stat)` 判断进程是否因信号退出。若为真，再用 `WTERMSIG(stat) == SIGKILL` 确认终止信号为 9。[Apple 退出状态说明](https://developer.apple.com/documentation/endpointsecurity/es_event_exit_t/stat)

## 记录能支持哪些结论

| 可用记录 | 可以确认 |
| --- | --- |
| 同一目标实例的信号 9 发送记录和信号 9 退出记录 | 指定发送方向该实例发送了 `SIGKILL`，该实例随后因 `SIGKILL` 退出。 |
| 仅有信号 9 的 `signal` 记录 | 发送方、接收方和信号已知，退出结果未知。 |
| 仅有解码为信号 9 的 `exit` 记录 | 该实例因 `SIGKILL` 退出，发送方未知。 |
| 仅有统一日志中的 `termination reported by launchd` | 进程已退出，终止信号和发送方未知。 |

进程向自身发送信号时，Endpoint Security 不会生成对应的 `signal` 事件。因此，缺少发送记录时也不能据此推断发送方。[Apple 信号事件说明](https://developer.apple.com/documentation/endpointsecurity/es_event_signal_t)

长期监控可使用具备 Endpoint Security 客户端授权的独立组件持续订阅。按目标过滤时，保留目标作为接收方的 `signal` 事件和目标自身的 `exit` 事件，才能关联发送动作与退出结果。[Apple 客户端授权说明](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.endpoint-security.client)
