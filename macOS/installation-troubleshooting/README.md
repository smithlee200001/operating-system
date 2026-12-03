# macOS 软件安装排查

查某个软件**何时安装或更新过**，先看 `/Library/Receipts/InstallHistory.plist`。拿到日期、版本和包标识后，再到 `/var/log/install.log` 及其轮转归档中还原那次安装的过程。

## 两种记录各能回答什么

| 排查问题 | `InstallHistory.plist` | `install.log` |
| --- | --- | --- |
| 记录了什么？ | 每条是一次安装或更新的摘要。常见字段有日期、软件名称、版本、安装进程和包标识，部分字段可能为空。 | 按时间记录安装过程。一次安装可产生多行，涉及安装包路径、进程和 PID、脚本输出、回执及最终结果。 |
| 适合查什么？ | 某个软件有哪些安装日期和版本，哪些记录来自系统安装器或 Mac App Store。 | 哪个进程调用了安装器、用了哪个包、在哪一步报错，以及安装最后是否成功。 |
| 怎么统计次数？ | 按匹配的历史条目计数。同一版本可以出现多次，一条记录也可以包含多个包标识。 | 按每次安装的开始和结束归并相关行，统计已确认的安装事件。仅按软件名搜索会同时命中解包、写回执和注册组件等步骤。 |
| 能追溯多久？ | 可以保留多年前的摘要。通过系统安装器、Mac App Store 和 Apple 软件更新服务安装的软件通常在这里有记录。 | 取决于当前日志和现存归档覆盖的日期。较早的安装可能只剩下 plist 中的摘要。 |

## 查询示例

**查历史。** 用 macOS 自带的 `plutil` 展开 plist，在分页器中输入 `/OneDrive` 或包标识搜索，按 `n` 跳到下一处，按 `q` 退出。核对同一条目里的 `date`、`displayName`、`displayVersion`、`processName` 和 `packageIdentifiers`。与文本日志对齐时间时，先核对两边的时区。

```bash
plutil -p /Library/Receipts/InstallHistory.plist | less
```

**查安装过程。** 下面以 Microsoft OneDrive 为例，同时匹配产品名和包标识。`grep` 的 `-i` 忽略大小写，`-n` 显示行号，`-C 3` 保留前后三行。第二条命令搜索所有现存的 gzip 轮转归档。

```bash
grep -inE -C 3 'Microsoft OneDrive|com\.microsoft\.OneDrive' /var/log/install.log
find /var/log -maxdepth 1 -name 'install.log*.gz' -exec zgrep -inE -C 3 'Microsoft OneDrive|com\.microsoft\.OneDrive' {} +
```

## 怎样解释结果

- **记录缺失。** 从磁盘映像拖拽复制应用，或由应用自带的更新器直接替换文件，可能不会留下系统安装条目。排查 Chrome 时，系统安装历史只有一条 Chrome 记录，后续升级可以从 Google Updater 的 `updater_history.jsonl` 查到。
- **触发来源。** 安装日志中的调用链可以定位本机发起进程。`uid=0` 表示安装器以 root 权限运行。若要追溯到某位管理员或某次远程任务，还需要相应的管理端审计或下发记录。
- **当前版本。** 历史文件描述已经发生的事件。确认当前安装版本应查看应用包的 `Contents/Info.plist`，确认正在运行的版本应查看主进程实际加载的可执行文件或框架。

## 本机案例：Microsoft OneDrive

截至 2026-12-03，按显示名称 `Microsoft OneDrive` 统计，安装历史有 **31 条**。其中 **14 条**能按完成时间逐秒对应到 `install.log.0.gz`。这 14 次都是 OneDrive 自带的更新进程 `StandaloneUpdaterDaemon` 调用 `/usr/sbin/installer` 安装 `OneDrive.pkg`，每次安装包的版本都比上一次高。下表使用北京时间。

| 时段 | 安装历史 | 系统安装日志 |
| --- | --- | --- |
| 2024-01-02 | Microsoft 365 套件的一条记录包含包标识 `com.microsoft.OneDrive`，单独计入套件安装。 | 早于现存日志。 |
| 2025-01-21 至 2025-06-18 | 17 条 OneDrive 单独安装记录，版本字段均为空。 | 现存归档从 2025-06-27 开始，这 17 次的具体版本和调用方无法从中还原。 |
| 2025-07-01 至 2025-11-18 | 14 条 OneDrive 单独安装记录，版本字段也为空。 | 14 次均有安装完成记录。从同次安装的 `PKLeopardPackage` 行可读出包版本，由 `25.105.601` 升至 `25.206.1021`。 |

按包标识 `com.microsoft.OneDrive` 查询可以找到 **32 条**相关历史，包含上表的 1 次套件安装和 31 次单独安装。只按软件名称查询会漏掉最早的套件记录。

以 2025-11-18 的最后一次更新为例，在 `install.log.0.gz` 解压后的第 126076 行可以看到更新进程，第 126084 行给出包版本 `25.206.1021`，第 126139 行在 17:01:30 记录了 `Installed "Microsoft OneDrive" ()`。完成行的版本为空，仍可从同次安装的包信息补全。核对当日，本机 `/Applications/OneDrive.app` 的版本与 `pkgutil --pkg-info com.microsoft.OneDrive` 的回执版本也都是 `25.206.1021`。
