# YishuPulse（奕舒）

Windows 桌面数字伙伴：活体吐息桌面背景 + 奕舒卡片，接入本机 Claude CLI 直接对话。

## 功能

- **活体吐息桌面背景**：挂在桌面图标下层（WorkerW）的呼吸壁纸——呼吸光环、浮游光点、底部波纹，随 CPU / 时段 / 专注状态切换主题与节律
- **奕舒外星人**：卡片头像与桌面中心的大外星人，对话（思考 / 回复）时嘴型开合
- **Claude 对话**：卡片输入框直接调用本机 `claude.exe`，回复显示在卡片内；`-c` 连续对话记忆
- **语义启动器**：输入"打开××"按应用名模糊匹配并启动
- **系统代谢**：一键清理 %TEMP% 旧文件、归档下载目录；夜间自动代谢
- **托盘常驻**：全局热键 `Alt+Y` / `Ctrl+Alt+Space` 呼出卡片

## 运行

```powershell
cscript //nologo .\launch_pulse.vbs
```

- **登录自启**：计划任务 `YishuPulse` → `powershell.exe -File ...\YishuPulse.ps1`
- **每晚代谢**：计划任务 `PC-Metabolism-Evening` → `metabolize.ps1 -Clean -Notify`
- **退出**：托盘右键 → "退出 YishuPulse（还原桌面背景）"

## 目录

| 文件 | 作用 |
|---|---|
| `YishuPulse.ps1` | 主程序：WPF 界面、呼吸动画、壁纸、Claude CLI 调用 |
| `semantic-launcher.ps1` | 语义启动器：应用目录生成 + 模糊匹配（被主程序 dot-source） |
| `metabolize.ps1` | 代谢脚本：清理临时文件、归档下载 |
| `launch_pulse.vbs` | 无窗口启动器（热键 / 计划任务 / 双击用） |
| `tools/ui-smoke.ps1` | UI 冒烟测试：热键开卡片 → 提问 → 校验回复 |
| `apps-index.json` | 语义目录缓存（自动生成，不入库） |
| `apps-usage.json` | 应用使用统计（自动生成，不入库） |
| `logs/` | 运行日志（不入库） |
| `shortcuts-backup/` | 桌面快捷方式备份（不入库） |
| `.yishu-session/` | Claude CLI 会话工作目录（不入库） |

## Claude CLI 对接

- 可执行文件：`%APPDATA%\npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe`（`$script:claudeExe`）
- 调用参数：`-c -p --output-format text --append-system-prompt "<奕舒人设>"`
- 问题从 **stdin（UTF-8）** 传入，避免中文 / 引号转义问题
- 工作目录 `.yishu-session/`，`-c` 自动续最近会话；删除 `%USERPROFILE%\.claude\projects\C--Users-Administrator-YishuPulse--yishu-session\` 可重置记忆
- 超时 150 秒自动取消（`ClaudeRunner.Cancel()` 杀进程）

## 冒烟测试

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\ui-smoke.ps1
```

通过热键打开卡片、向 Claude 提一个问题、等待回复并输出（约 10~40 秒）。纯 UIA 校验，不做截图。

## 环境

- Windows 10 / 11，Windows PowerShell 5.1
- 本机已安装并登录 Claude Code CLI
- `.ps1` 需保存为 UTF-8 with BOM（原因见 CLAUDE.md）
