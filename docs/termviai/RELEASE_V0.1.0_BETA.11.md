# TermViAI v0.1.0-beta.11

适用于 Windows 10/11 x86_64。

## 12 月 7 日更新

- SSH 终端现在检查当前连接上的对端回复。启用保活后，探测连续三个保活间隔未获回复，会话将显示离线并提供重连入口。通过跳板建立下一跳失败时，展开日志可查看原因，并可在原跳板上重试该节点。
- New Tab 的 **Saved Hosts** 支持按分组筛选，可与搜索及多选配合使用。
- 修复调整窗口宽度时 Hosts 卡片变成窄条，以及首页 **Tab Groups**、**Saved Workspaces** 等区块卡片重叠的问题。

## Hosts 与 SSH

- 在主机编辑页点击 **Host Chaining** 可查看和配置跳板。连接时，链路图显示当前节点，按阶段提示指纹确认、认证、连接失败或重试。
- 修改已保存主机或跳板后，失败的会话、监控和符合自动重连设置的转发可使用新配置恢复。已建立的连接继续运行。遇到新指纹或认证要求时，界面会提示确认。
- **Add Existing Hosts** 按来源分组，未分组主机置顶。搜索支持名称、地址、用户名和组路径，可以跨搜索勾选并一次移入目标组。

## 终端与工作区

- 新增全局命令面板、同主机分屏和窗格缩放。按 **Ctrl+Shift+F** 搜索终端历史，关闭搜索后键盘焦点回到终端。
- 在 Settings 中选择新本地终端使用的 Shell，支持命令提示符、Windows PowerShell 5.1 和已安装的 PowerShell 7。内置 Nerd Font 符号字体可显示终端提示符中的图标。

## Monitor

- 主机列表支持排序。在 Monitor 中可直接打开终端，并将这个会话移入标签页。
- NPU 进程详情的工作目录和命令均使用可换行的只读文本框。选中内容后按 **Ctrl+C** 即可复制。

## 安装与校验

退出旧版，将 `TermViAI-v0.1.0-beta.11-windows-x86_64.zip` 解压到新目录，运行 `TermViAI.exe`。应用会继续使用现有数据目录。可在 PowerShell 中计算压缩包的 SHA256，与发布页的同名 `.sha256` 文件核对。

```powershell
Get-FileHash .\TermViAI-v0.1.0-beta.11-windows-x86_64.zip -Algorithm SHA256
```
