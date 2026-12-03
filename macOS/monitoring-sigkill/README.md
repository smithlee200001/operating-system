# 在 macOS 上追查进程被强制终止的原因

要查明哪个进程向目标发送了 `SIGKILL`（信号 9），以及目标是否因此退出，应在问题发生前让独立观察进程订阅 Endpoint Security 的 `signal` 和 `exit` 事件。目标进程无法捕获 `SIGKILL`，因此无法在收到该信号时自行记录退出原因。

## 采集事件

### 使用 Rust 启动器

在安装了 Rust 和系统自带 `/usr/bin/eslogger` 的 Mac 上，从仓库根目录执行：

```bash
cargo run --manifest-path macOS/monitoring-sigkill/Cargo.toml
```

启动器会打开“系统设置 → 隐私与安全性 → 完全磁盘访问权限”。给**运行这条命令的终端应用**（例如“终端”或 iTerm）开启权限，再回到终端按回车。如果系统要求退出并重新打开终端，重开后回到仓库根目录，用下面的命令直接开始采集。以后从已授权的终端采集也可使用这条命令。

```bash
cargo run --manifest-path macOS/monitoring-sigkill/Cargo.toml -- --record-only
```

启动器自动在本项目的 `Cargo.toml` 旁创建 `log/` 目录，并在终端显示本次日志的完整路径。按 `sudo` 提示输入管理员密码后，事件写入 `macOS/monitoring-sigkill/log/es-events-<时间戳>-<进程号>.jsonl`。按 `Ctrl-C` 停止。若启动失败，请查看终端中的错误；日志文件可能已创建但仍为空。

个人 Mac 需要用户在系统设置中批准完全磁盘访问权限，`sudo` 只负责以超级用户身份运行采集器。受管 Mac 可由管理员通过 MDM 的 PPPC 配置预先授予相应应用 `SystemPolicyAllFiles` 权限。[Apple 完全磁盘访问权限说明](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox) · [Apple 设备管理说明](https://support.apple.com/guide/deployment/dep38df53c2a/web)

### 直接使用 eslogger

临时排查时，给运行命令的终端开启“完全磁盘访问权限”，然后从仓库根目录执行：

```bash
(
  # 限制新建目录和日志文件的访问权限，并与 Rust 启动器共用日志目录。
  umask 077
  log_dir="macOS/monitoring-sigkill/log"
  mkdir -p "$log_dir" || exit 1
  sudo /usr/bin/eslogger signal exit > "$log_dir/es-events-$(date +%Y%m%d-%H%M%S)-$$.jsonl"
)
```

复现后按 `Ctrl-C` 停止采集。日志包含采集期间系统范围内观察到的信号和退出事件。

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
