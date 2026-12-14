# TermViAI v0.1.0-beta.12

适用于 Windows 10/11 x86_64。

## SSH 代理

- 修复部分 Node.js 代理在密码认证前报 `open EISDIR` 并断开的问题。Windows 上的 `ProxyCommand` 现在通过标准输入输出管道收发数据，代理日志与 SSH 数据分开传输。
- 修复程序路径、脚本路径或参数带引号时，代理启动失败或 Node.js 报 `Cannot find module` 的问题。可以继续使用 SSH 配置中已有的 IP 匹配规则。

## 终端显示

- 终端现在会淡化显示使用弱化样式的文字，例如部分 Shell 的命令预测。Ink 和 Navy 主题下的灰色、白色和亮白色更容易区分。
- 支持独立的下划线颜色和波浪下划线。本地 Shell 和 SSH 会话会设置或请求设置 `COLORTERM=truecolor`，远端是否接受取决于 SSH 服务器配置。

## 安装与校验

退出旧版，将 `TermViAI-v0.1.0-beta.12-windows-x86_64.zip` 解压到新目录，运行 `TermViAI.exe`。应用会继续使用现有数据目录。外部代理程序仍需自行安装。

在 PowerShell 中计算压缩包的 SHA256，与发布页的同名 `.sha256` 文件核对。

```powershell
Get-FileHash .\TermViAI-v0.1.0-beta.12-windows-x86_64.zip -Algorithm SHA256
```
