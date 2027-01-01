# TermViAI v0.1.0-beta.13

适用于 Windows 10/11 x86_64。

## SSH 会话与布局恢复

- 连接 Linux 主机后，客户端自动探测可选的 `termviai-server`。未安装或协议不兼容时，新连接继续使用普通 SSH。客户端不会自动安装服务。
- 配套服务端 v0.1.0-beta.1 使用协议 v1，独立发布在 `hanwlax/TermViAI-server`，下载需要仓库访问权限。管理员可将对应架构的程序安装到 `$HOME/.termviai/bin/termviai-server`。设备身份由 Windows 凭据管理器保存，无需单独配置。
- 标题带 `Persistent` 的窗格支持接回原 Shell。保留标签页并退出整个应用，下次启动会尝试恢复布局、焦点和对应会话。普通 SSH 无法恢复原进程。远端守护进程重启后原会话会丢失，恢复画面也可能缺少部分历史输出。

**主动关闭前请留意确认框。** 选择 `End session(s)` 会结束相应远端 PTY，可能中断任务。选择 `Keep sessions` 可保留远端会话。关闭确认设置后，点击 × 会直接结束在线会话。

## 性能与交互

- 修复监控复用 SSH 连接时，两次采集之间线程忙轮询的问题。在四路空闲连接对照测试中，修复前约占 3.99 个逻辑核，修复后四轮采样均未测到 CPU 时间增量。该测试不含窗口绘制。
- 修复滚动历史缓冲区回绕后搜索可能崩溃的问题。有本地选区时，Ctrl+Insert 用于复制，避免按键传入远端或广播到其他窗格。
- 改善窗口缩放和图形设备重置后的渲染恢复，修复图标字体回退和退出时的窗口句柄错误。
- 支持短时只读查看已保存的主机密码，失焦或 15 秒后自动隐藏。修复监控详情长文本滚动和连续网络变化时端口转发恢复延迟。

## 安装与校验

退出旧版，将 ZIP 解压到新目录并运行 `TermViAI.exe`。应用沿用现有数据目录。可用 PowerShell 核对下载文件与同名 `.sha256` 文件。

```powershell
Get-FileHash .\TermViAI-v0.1.0-beta.13-windows-x86_64.zip -Algorithm SHA256
```

[会话设计与恢复边界](https://github.com/hanwlax/TermViAI/blob/v0.1.0-beta.13/docs/termviai/PERSISTENT_SSH.md) · [测试记录](https://github.com/hanwlax/TermViAI/blob/v0.1.0-beta.13/docs/termviai/PERSISTENT_SSH_TESTS.md)
